//! Settings ▸ Tools ▸ MCP Server (D-693) and Settings ▸ Tools ▸ AI
//! Agents ▸ MCP Servers (D-694), as IntelliJ's pages: built by the
//! workbench in the Settings window (`settings_dialog::CUSTOM_PAGES`),
//! editing the window's working copy, so Apply, OK and Cancel work as on
//! any page.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Rect, Size, Style,
};
use oxide_ui::kit::widgets::{
    Button, ButtonSize, Dialog, Hairline, Label, Panel, Prose, TextField, Toggle,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use serde_json::Value;

use crate::agent_pages::{
    self, ENABLED_KEY, McpServerDef, PORT_KEY, PROJECT_SERVERS_KEY, SERVERS_KEY, parse_servers,
    servers_json,
};
use crate::agents::McpClient;
use crate::settings::Scope;
use crate::settings_dialog::Draft;

fn px(v: f32) -> LengthPercentage {
    LengthPercentage::length(v)
}

pub(crate) fn column(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: px(0.0),
            height: px(gap),
        },
        ..Default::default()
    }
}

pub(crate) fn row(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: px(gap),
            height: px(0.0),
        },
        ..Default::default()
    }
}

pub(crate) fn spacer() -> Panel {
    Panel::new(Style {
        flex_grow: 1.0,
        size: Size {
            width: Dimension::auto(),
            height: Dimension::length(1.0),
        },
        ..Default::default()
    })
}

/// The page's body: a column under the breadcrumb.
pub(crate) fn body(tree: &mut WidgetTree, parent: WidgetId) -> WidgetId {
    tree.add_child(
        parent,
        Panel::new(Style {
            padding: Rect {
                left: px(0.0),
                right: px(16.0),
                top: px(4.0),
                bottom: px(16.0),
            },
            ..column(10.0)
        }),
    )
}

/// A section's title over a hairline, as the generated pages have them.
pub(crate) fn section(tree: &mut WidgetTree, parent: WidgetId, title: &str) {
    let r = tree.add_child(
        parent,
        Panel::new(Style {
            margin: Rect {
                left: LengthPercentageAuto::length(0.0),
                right: LengthPercentageAuto::length(0.0),
                top: LengthPercentageAuto::length(8.0),
                bottom: LengthPercentageAuto::length(0.0),
            },
            ..row(8.0)
        }),
    );
    tree.add_child(r, Label::new(title).color(theme::UI_TEXT_SECONDARY));
    tree.add_child(r, Hairline(theme::SEPARATOR.into()));
}

pub(crate) fn note(tree: &mut WidgetTree, parent: WidgetId, text: &str, error: bool) -> WidgetId {
    tree.add_child(
        parent,
        Prose::new(text).size(12.0).color(if error {
            theme::ERROR_TEXT
        } else {
            theme::UI_TEXT_SECONDARY
        }),
    )
}

/// What the MCP Server page asks of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum ServerOutcome {
    /// Copy this to the clipboard.
    Copy(String),
}

#[derive(Clone, Debug, PartialEq)]
enum ServerReq {
    Enable(bool),
    Brave(bool),
    Banner(bool),
    Port(String),
    Configure(usize, bool),
    Copy(bool),
}

/// Settings ▸ Tools ▸ MCP Server.
pub struct ServerPage {
    parent: WidgetId,
    draft: Draft,
    clients: Vec<McpClient>,
    home: Option<PathBuf>,
    reqs: Rc<RefCell<Vec<ServerReq>>>,
    /// Enabling: the consent dialog and its answer.
    consent: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
    status: Option<(String, bool)>,
    /// What the page was built from.
    shown: Option<String>,
    /// Each client's installed and configured, as last read; the read
    /// under way on a worker, its answer, and when the last began
    /// (D-709: never the disk on the UI thread, which looks through
    /// `PATH` and reads each client's configuration).
    clients_state: Vec<(bool, bool)>,
    probe: Probe,
    probing: bool,
    probed: Option<std::time::Instant>,
    wake: Option<oxide_ui::Waker>,
}

/// The clients' states as a worker read them.
type Probe = std::sync::Arc<std::sync::Mutex<Option<Vec<(bool, bool)>>>>;

/// How often the clients' states are read again while the page shows.
const PROBE_EVERY: std::time::Duration = std::time::Duration::from_secs(3);

impl ServerPage {
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        draft: Draft,
        clients: Vec<McpClient>,
        home: Option<PathBuf>,
        wake: Option<oxide_ui::Waker>,
    ) -> Self {
        let mut p = Self {
            parent,
            draft,
            clients_state: vec![(false, false); clients.len()],
            clients,
            home,
            reqs: Rc::default(),
            consent: None,
            status: None,
            shown: None,
            probe: Default::default(),
            probing: false,
            probed: None,
            wake,
        };
        p.start_probe();
        p.rebuild(tree);
        p
    }

    /// Read the clients' states again, on a worker.
    fn start_probe(&mut self) {
        if self.probing {
            return;
        }
        self.probing = true;
        self.probed = Some(std::time::Instant::now());
        let (clients, home, out, wake) = (
            self.clients.clone(),
            self.home.clone(),
            self.probe.clone(),
            self.wake.clone(),
        );
        std::thread::spawn(move || {
            let states: Vec<(bool, bool)> = clients
                .iter()
                .map(|c| match &home {
                    Some(h) => ((c.installed)(h), agent_pages::client_configured(c, h)),
                    None => (false, false),
                })
                .collect();
            if let Ok(mut o) = out.lock() {
                *o = Some(states);
            }
            if let Some(w) = wake {
                w.wake();
            }
        });
    }

    /// The worker's answer taken; another read started if it's time.
    fn take_probe(&mut self) {
        if let Some(states) = self.probe.lock().ok().and_then(|mut o| o.take()) {
            self.clients_state = states;
            self.probing = false;
        }
        if !self.probing && self.probed.is_none_or(|t| t.elapsed() >= PROBE_EVERY) {
            self.start_probe();
        }
    }

    /// What the page shows, besides text fields being typed in.
    fn key(&self) -> String {
        let s = self.draft.0.borrow();
        format!(
            "{}|{}|{}|{:?}|{:?}|{:?}",
            s.bool(ENABLED_KEY),
            s.bool(crate::ide_tools::BRAVE_KEY),
            s.bool(agent_pages::BANNER_KEY),
            crate::mcp_server::running_port(),
            self.clients_state,
            self.status
        )
    }

    fn rebuild(&mut self, tree: &mut WidgetTree) {
        self.shown = Some(self.key());
        for c in tree.children(self.parent).to_vec() {
            tree.remove(c);
        }
        let b = body(tree, self.parent);
        let (on, brave, banner, port) = {
            let s = self.draft.0.borrow();
            (
                s.bool(ENABLED_KEY),
                s.bool(crate::ide_tools::BRAVE_KEY),
                s.bool(agent_pages::BANNER_KEY),
                s.int(PORT_KEY),
            )
        };
        let r = self.reqs.clone();
        tree.add_child(
            b,
            Toggle::new("Enable MCP Server", on)
                .on_change(move |_, v| r.borrow_mut().push(ServerReq::Enable(v))),
        );
        note(
            tree,
            b,
            "MCP clients on this computer (coding agents' command-line tools, and others) can use the IDE's tools: its problems, symbols, refactorings, builds, runs and Terminal, files, search and version control. Only clients with the server's token connect, and only from this computer.",
            false,
        );
        let running = crate::mcp_server::running_port();
        let state = match (on, running) {
            (true, Some(p)) => format!("Running at http://127.0.0.1:{p}/mcp"),
            (true, None) => "Starts when you click Apply or OK.".to_string(),
            (false, Some(_)) => "Stops when you click Apply or OK.".to_string(),
            (false, None) => "Not running.".to_string(),
        };
        tree.add_child(b, Label::new(state).color(theme::UI_TEXT));
        let pr = tree.add_child(b, Panel::new(row(8.0)));
        tree.add_child(pr, Label::new("Port:").color(theme::UI_TEXT_LABEL));
        let r = self.reqs.clone();
        let mut field = TextField::new("64360").width(90.0);
        field.set_text(port.to_string());
        tree.add_child(
            pr,
            field.on_change(move |_, t| r.borrow_mut().push(ServerReq::Port(t.to_string()))),
        );
        tree.add_child(
            pr,
            Label::new("The next free one is used if it's taken.").color(theme::UI_TEXT_SECONDARY),
        );
        let r = self.reqs.clone();
        tree.add_child(
            b,
            Toggle::new(
                "Run shell commands and run configurations without confirmation (brave mode)",
                brave,
            )
            .on_change(move |_, v| r.borrow_mut().push(ServerReq::Brave(v))),
        );
        section(tree, b, "Clients Auto-Configuration");
        note(
            tree,
            b,
            "Auto-Configure adds the IDE's server to a client's own settings, as `oxide-ide`: the client starts `oxide mcp`, which connects to the IDE that's running. Restart the client to load it.",
            false,
        );
        for (i, c) in self.clients.iter().enumerate() {
            let line = tree.add_child(b, Panel::new(row(10.0)));
            tree.add_child(
                line,
                Label::new(c.name).with_style(Style {
                    size: Size {
                        width: Dimension::length(130.0),
                        height: Dimension::auto(),
                    },
                    ..Default::default()
                }),
            );
            let (installed, configured) = self.clients_state.get(i).copied().unwrap_or_default();
            let (state, error) = match (installed, configured) {
                (_, true) => ("Configured", false),
                (true, false) => ("Not configured", false),
                (false, false) => ("Not installed", false),
            };
            tree.add_child(
                line,
                Label::new(state).color(if error {
                    theme::ERROR_TEXT
                } else {
                    theme::UI_TEXT_SECONDARY
                }),
            );
            tree.add_child(line, spacer());
            let r = self.reqs.clone();
            let title = if configured {
                "Remove"
            } else {
                "Auto-Configure"
            };
            let mut button = Button::new(title).size(ButtonSize::Compact);
            if configured {
                button = button.outlined();
            }
            tree.add_child(
                line,
                button.on_click(move |_| r.borrow_mut().push(ServerReq::Configure(i, !configured))),
            );
        }
        if self.clients.is_empty() {
            note(
                tree,
                b,
                "No coding agent's client is known to OxIDE.",
                false,
            );
        }
        if let Some((text, error)) = &self.status {
            note(tree, b, text, *error);
        }
        section(tree, b, "Manual Client Configuration");
        note(
            tree,
            b,
            "For other clients: the stdio command (`oxide mcp`, which reaches the running IDE), or the Streamable HTTP endpoint with its token.",
            false,
        );
        let copy = tree.add_child(b, Panel::new(row(8.0)));
        for (title, stdio) in [
            ("Copy Stdio Config", true),
            ("Copy HTTP Stream Config", false),
        ] {
            let r = self.reqs.clone();
            tree.add_child(
                copy,
                Button::new(title)
                    .size(ButtonSize::Compact)
                    .outlined()
                    .on_click(move |_| r.borrow_mut().push(ServerReq::Copy(stdio))),
            );
        }
        section(tree, b, "Terminal");
        let r = self.reqs.clone();
        tree.add_child(
            b,
            Toggle::new(
                "Suggest configuring a client that starts in the Terminal",
                banner,
            )
            .on_change(move |_, v| r.borrow_mut().push(ServerReq::Banner(v))),
        );
    }

    fn set(&self, key: &str, v: Value) {
        self.draft.0.borrow_mut().set(key, Some(v), Scope::Global);
    }

    /// Each frame while it shows.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Vec<ServerOutcome> {
        let mut out = Vec::new();
        self.take_probe();
        if let Some((overlay, choice)) = &self.consent {
            let (overlay, choice) = (*overlay, choice.clone());
            match choice.get() {
                Some(c) => {
                    tree.close_overlay(overlay);
                    self.consent = None;
                    self.set(ENABLED_KEY, Value::Bool(c == 0));
                }
                None if !tree.is_overlay(overlay) => {
                    self.consent = None;
                    self.set(ENABLED_KEY, Value::Bool(false));
                }
                None => {}
            }
        }
        let reqs: Vec<ServerReq> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            match r {
                ServerReq::Enable(true) => {
                    self.set(ENABLED_KEY, Value::Bool(true));
                    let (overlay, choice) = Dialog::show(
                        tree,
                        "Enable MCP Server?",
                        &[
                            "Clients connected to the MCP server can read and change your project's files (only",
                            "the project's, and files open in the editor), run commands, run configurations and",
                            "builds (asking you first unless brave mode is on; in Safe Mode only once the project",
                            "is trusted), and see your project's problems, history and changes.",
                            "Only programs on this computer that have its token can connect.",
                        ],
                        &["Enable", "Cancel"],
                        0,
                        1,
                    );
                    self.consent = Some((overlay, choice));
                }
                ServerReq::Enable(false) => self.set(ENABLED_KEY, Value::Bool(false)),
                ServerReq::Brave(v) => self.set(crate::ide_tools::BRAVE_KEY, Value::Bool(v)),
                ServerReq::Banner(v) => self.set(agent_pages::BANNER_KEY, Value::Bool(v)),
                ServerReq::Port(t) => {
                    if let Ok(p) = t.trim().parse::<i64>()
                        && (1024..=65535).contains(&p)
                    {
                        self.set(PORT_KEY, Value::from(p));
                    }
                }
                ServerReq::Configure(i, on) => {
                    let (Some(c), Some(home)) = (self.clients.get(i), &self.home) else {
                        continue;
                    };
                    self.status = Some(match agent_pages::configure_client(c, home, on) {
                        Ok(path) if on => (
                            format!(
                                "{} is configured ({}). Restart it to load the server.",
                                c.name,
                                crate::welcome::recent::tilde(&path)
                            ),
                            false,
                        ),
                        Ok(path) => (
                            format!(
                                "Removed the server from {} ({}).",
                                c.name,
                                crate::welcome::recent::tilde(&path)
                            ),
                            false,
                        ),
                        Err(e) => (format!("Couldn't configure {}: {e}", c.name), true),
                    });
                    // Its state read again at once.
                    self.probing = false;
                    *self.probe.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    self.start_probe();
                }
                ServerReq::Copy(stdio) => {
                    out.push(ServerOutcome::Copy(agent_pages::manual_config(stdio)));
                    self.status = Some((
                        if stdio {
                            "Copied the stdio configuration.".into()
                        } else {
                            "Copied the HTTP configuration, with its token: keep it private.".into()
                        },
                        false,
                    ));
                }
            }
        }
        if self.consent.is_none() && self.shown.as_deref() != Some(&self.key()) {
            self.rebuild(tree);
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq)]
enum ServersReq {
    Toggle(bool, usize, bool),
    Edit(bool, usize),
    Remove(bool, usize),
    Add(bool),
}

/// An edit of a server's JSON under way: its dialog, the choice, the
/// text typed, and what's edited (project, index; `None`: new).
struct Editing {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    text: Rc<RefCell<String>>,
    project: bool,
    index: Option<usize>,
}

/// Settings ▸ Tools ▸ AI Agents ▸ MCP Servers: the servers agents are
/// given, the global ones and the project's.
pub struct ServersPage {
    parent: WidgetId,
    draft: Draft,
    reqs: Rc<RefCell<Vec<ServersReq>>>,
    editing: Option<Editing>,
    status: Option<(String, bool)>,
    shown: Option<String>,
}

const TEMPLATE: &str = "{\n  \"mcpServers\": {\n    \"name\": {\n      \"command\": \"npx\",\n      \"args\": [\"-y\", \"package\"],\n      \"env\": {}\n    }\n  }\n}";

impl ServersPage {
    pub fn build(tree: &mut WidgetTree, parent: WidgetId, draft: Draft) -> Self {
        let mut p = Self {
            parent,
            draft,
            reqs: Rc::default(),
            editing: None,
            status: None,
            shown: None,
        };
        p.rebuild(tree);
        p
    }

    fn servers(&self, project: bool) -> Result<Vec<McpServerDef>, String> {
        let s = self.draft.0.borrow();
        let text = if project {
            s.get_in(PROJECT_SERVERS_KEY, Scope::Project)
                .and_then(|v| v.as_str().map(str::to_string))
                .unwrap_or_default()
        } else {
            s.text(SERVERS_KEY)
        };
        parse_servers(&text)
    }

    fn store(&self, project: bool, servers: &[McpServerDef]) {
        let text = servers_json(servers);
        let mut s = self.draft.0.borrow_mut();
        if project {
            let v = (!text.is_empty()).then(|| Value::String(text));
            s.set(PROJECT_SERVERS_KEY, v, Scope::Project);
        } else {
            s.set(SERVERS_KEY, Some(Value::String(text)), Scope::Global);
        }
    }

    fn key(&self) -> String {
        format!(
            "{:?}|{:?}|{:?}",
            self.servers(false),
            self.servers(true),
            self.status
        )
    }

    fn rebuild(&mut self, tree: &mut WidgetTree) {
        self.shown = Some(self.key());
        for c in tree.children(self.parent).to_vec() {
            tree.remove(c);
        }
        let b = body(tree, self.parent);
        note(
            tree,
            b,
            "MCP servers give agents more tools and data sources. They're passed to the sessions you start from now on; an agent that only runs some kinds of server (HTTP, SSE) gets those it runs. The project's servers are kept with the project, and one with a global server's name replaces it there.",
            false,
        );
        for project in [false, true] {
            section(tree, b, if project { "This Project" } else { "Global" });
            match self.servers(project) {
                Err(e) => {
                    note(
                        tree,
                        b,
                        &format!("The servers' JSON can't be read: {e}"),
                        true,
                    );
                }
                Ok(list) => {
                    if list.is_empty() {
                        note(tree, b, "None.", false);
                    }
                    for (i, s) in list.iter().enumerate() {
                        let line = tree.add_child(b, Panel::new(row(10.0)));
                        let r = self.reqs.clone();
                        tree.add_child(
                            line,
                            Toggle::new(s.name.clone(), s.enabled).on_change(move |_, v| {
                                r.borrow_mut().push(ServersReq::Toggle(project, i, v))
                            }),
                        );
                        tree.add_child(
                            line,
                            Label::new(s.summary())
                                .elide()
                                .color(theme::UI_TEXT_SECONDARY),
                        );
                        tree.add_child(line, spacer());
                        let r = self.reqs.clone();
                        tree.add_child(
                            line,
                            Button::new("Edit…")
                                .size(ButtonSize::Compact)
                                .outlined()
                                .on_click(move |_| {
                                    r.borrow_mut().push(ServersReq::Edit(project, i))
                                }),
                        );
                        let r = self.reqs.clone();
                        tree.add_child(
                            line,
                            Button::new("Remove")
                                .size(ButtonSize::Compact)
                                .outlined()
                                .on_click(move |_| {
                                    r.borrow_mut().push(ServersReq::Remove(project, i))
                                }),
                        );
                    }
                }
            }
            let r = self.reqs.clone();
            tree.add_child(
                b,
                Button::new(if project {
                    "Add to Project…"
                } else {
                    "Add…"
                })
                .size(ButtonSize::Compact)
                .on_click(move |_| r.borrow_mut().push(ServersReq::Add(project))),
            );
        }
        if let Some((t, e)) = &self.status {
            note(tree, b, t, *e);
        }
    }

    fn open_editor(
        &mut self,
        tree: &mut WidgetTree,
        project: bool,
        index: Option<usize>,
        text: String,
        problem: Option<String>,
    ) {
        let shared: Rc<RefCell<String>> = Rc::new(RefCell::new(text.clone()));
        let s2 = shared.clone();
        let content: oxide_ui::kit::widgets::DialogContent = Box::new(move |tree, body| {
            let mut f = TextField::new("JSON")
                .multiline()
                .max_lines(18)
                .width(520.0);
            f.set_text(text);
            let id = tree.add_child(
                body,
                f.on_change(move |_, t| *s2.borrow_mut() = t.to_string()),
            );
            tree.set_focus(Some(id));
        });
        let what = if index.is_some() {
            "Edit MCP Server"
        } else {
            "Add MCP Servers"
        };
        let mut owned = vec![
            "In the usual JSON: `mcpServers`, each server by name, with a command".to_string(),
            "(and args, env) or a url (and headers; \"type\": \"sse\" for SSE).".to_string(),
        ];
        owned.extend(problem);
        let lines: Vec<&str> = owned.iter().map(String::as_str).collect();
        let (overlay, choice) =
            Dialog::show_with(tree, what, &lines, Some(content), &["OK", "Cancel"], 0, 1);
        self.editing = Some(Editing {
            overlay,
            choice,
            text: shared,
            project,
            index,
        });
    }

    pub fn sync(&mut self, tree: &mut WidgetTree) {
        if let Some(e) = &self.editing {
            let (overlay, choice) = (e.overlay, e.choice.get());
            match choice {
                Some(0) => {
                    tree.close_overlay(overlay);
                    let e = self.editing.take().expect("editing");
                    let text = e.text.borrow().clone();
                    match parse_servers(&text) {
                        Ok(new) if !new.is_empty() => {
                            let mut list = self.servers(e.project).unwrap_or_default();
                            if let Some(i) = e.index
                                && i < list.len()
                            {
                                list.remove(i);
                            }
                            for s in new {
                                list.retain(|x| x.name != s.name);
                                list.push(s);
                            }
                            self.store(e.project, &list);
                            self.status = None;
                        }
                        Ok(_) => self.open_editor(
                            tree,
                            e.project,
                            e.index,
                            text,
                            Some("Name at least one server.".into()),
                        ),
                        Err(err) => self.open_editor(
                            tree,
                            e.project,
                            e.index,
                            text,
                            Some(format!("Can't use it: {err}")),
                        ),
                    }
                }
                Some(_) => {
                    tree.close_overlay(overlay);
                    self.editing = None;
                }
                None if !tree.is_overlay(overlay) => self.editing = None,
                None => {}
            }
        }
        let reqs: Vec<ServersReq> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            match r {
                ServersReq::Toggle(project, i, on) => {
                    let mut list = self.servers(project).unwrap_or_default();
                    if let Some(s) = list.get_mut(i) {
                        s.enabled = on;
                        self.store(project, &list);
                    }
                }
                ServersReq::Remove(project, i) => {
                    let mut list = self.servers(project).unwrap_or_default();
                    if i < list.len() {
                        list.remove(i);
                        self.store(project, &list);
                    }
                }
                ServersReq::Edit(project, i) => {
                    let list = self.servers(project).unwrap_or_default();
                    if let Some(s) = list.get(i) {
                        let text = servers_json(std::slice::from_ref(s));
                        self.open_editor(tree, project, Some(i), text, None);
                    }
                }
                ServersReq::Add(project) => {
                    self.open_editor(tree, project, None, TEMPLATE.into(), None)
                }
            }
        }
        if self.editing.is_none() && self.shown.as_deref() != Some(&self.key()) {
            self.rebuild(tree);
        }
    }
}

/// The page of the Settings window the workbench builds and shows.
pub(crate) enum CustomPage {
    Server(ServerPage),
    Servers(ServersPage),
    Registry(Box<crate::agent_registry::RegistryPage>),
}

impl crate::Workbench {
    /// The clients Auto-Configure knows (the agents' CLIs), and the home
    /// folder whose configuration it edits.
    pub(crate) fn mcp_clients(&self) -> (Vec<McpClient>, Option<PathBuf>) {
        let clients = self
            .agents
            .contributions()
            .iter()
            .filter_map(|a| a.mcp_client)
            .collect();
        (clients, self.client_home.clone().or_else(agent_pages::home))
    }

    pub(crate) fn build_custom_page(
        &mut self,
        tree: &mut WidgetTree,
        path: &str,
        parent: WidgetId,
    ) -> Option<CustomPage> {
        let draft = crate::settings_dialog::Draft(self.settings_dialog.draft()?);
        let (clients, home) = self.mcp_clients();
        let t = self.settings_dialog.tree(tree)?;
        Some(match path {
            crate::settings_dialog::MCP_SERVER_PAGE => CustomPage::Server(ServerPage::build(
                t,
                parent,
                draft,
                clients,
                home,
                self.waker.clone(),
            )),
            crate::settings_dialog::AGENT_MCP_PAGE => {
                CustomPage::Servers(ServersPage::build(t, parent, draft))
            }
            crate::settings_dialog::REGISTRY_PAGE => CustomPage::Registry(Box::new(
                crate::agent_registry::RegistryPage::build(t, parent, draft, &self.registry),
            )),
            _ => return None,
        })
    }

    pub(crate) fn sync_custom_page(&mut self, tree: &mut WidgetTree) {
        let Some(page) = &mut self.custom_page else {
            return;
        };
        let Some(t) = self.settings_dialog.tree(tree) else {
            return;
        };
        match page {
            CustomPage::Server(p) => {
                for o in p.sync(t) {
                    let ServerOutcome::Copy(text) = o;
                    oxide_ui::clipboard::set(&text);
                }
            }
            CustomPage::Servers(p) => p.sync(t),
            CustomPage::Registry(p) => {
                let wake = self.waker.clone();
                let installed = p.sync(t, &mut self.registry, move || {
                    if let Some(w) = &wake {
                        w.wake();
                    }
                });
                if installed {
                    self.add_registry_agents();
                }
            }
        }
    }
}
