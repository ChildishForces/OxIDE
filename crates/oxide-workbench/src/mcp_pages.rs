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
use crate::mcp_tokens::{ClientToken, Kind, Tokens};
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
    /// Router mode on or off (S19).
    Router(bool),
    /// A tool offered (`true`) or not.
    Tool(String, bool),
    Port(String),
    Configure(usize, bool),
    /// Copy Stdio Config (`true`) or Copy HTTP Stream Config: the client's
    /// name asked first (D-777).
    Copy(bool),
    /// A client's token (D-777): revoked, made anew, or the client
    /// forgotten.
    Revoke(String),
    Regenerate(String),
    Forget(String),
}

/// The client's name being asked for, to copy a configuration (D-777):
/// its dialog, the answer, the name typed, and which configuration.
struct Naming {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    text: Rc<RefCell<String>>,
    stdio: bool,
}

/// Settings ▸ Tools ▸ MCP Server.
pub struct ServerPage {
    parent: WidgetId,
    draft: Draft,
    clients: Vec<McpClient>,
    home: Option<PathBuf>,
    /// OxIDE's data folder, where the clients' tokens are (D-777).
    data: Option<PathBuf>,
    reqs: Rc<RefCell<Vec<ServerReq>>>,
    /// Enabling: the consent dialog and its answer.
    consent: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
    naming: Option<Naming>,
    status: Option<(String, bool)>,
    /// What the page was built from.
    shown: Option<String>,
    /// Each client's installed and configured, and the clients' tokens,
    /// as last read; the read under way on a worker, its answer, and when
    /// the last began (D-709: never the disk on the UI thread, which looks
    /// through `PATH` and reads each client's configuration).
    clients_state: Vec<(bool, bool)>,
    tokens: Tokens,
    probe: Probe,
    probing: bool,
    probed: Option<std::time::Instant>,
    /// The local time zone, for "set up" and "last used" (asked once).
    offset: i32,
    wake: Option<oxide_ui::Waker>,
}

/// The clients' states and tokens as a worker read them.
type Probe = std::sync::Arc<std::sync::Mutex<Option<(Vec<(bool, bool)>, Tokens)>>>;

/// How often the clients' states are read again while the page shows.
const PROBE_EVERY: std::time::Duration = std::time::Duration::from_secs(3);

/// When `t` was, for a client's row: "moments ago", "12 minutes ago",
/// else as the log shows times ("Today 14:02", "22/11/2026").
fn when(t: u64, now: u64, offset: i32) -> String {
    let ago = now.saturating_sub(t);
    match ago {
        0..60 => "moments ago".into(),
        60..3600 => {
            let m = ago / 60;
            format!("{m} minute{} ago", if m == 1 { "" } else { "s" })
        }
        _ => oxide_git::when(t as i64, offset, now as i64),
    }
}

/// A client's row's detail: its token's state, when it was set up and
/// last used.
fn token_detail(c: &ClientToken, now: u64, offset: i32) -> String {
    if c.token.is_none() {
        return "Revoked: it can't connect until you regenerate its token or configure it again"
            .into();
    }
    format!(
        "Set up {} · {}",
        when(c.created, now, offset),
        match c.last_used {
            Some(t) => format!("last used {}", when(t, now, offset)),
            None => "not used yet".into(),
        }
    )
}

impl ServerPage {
    pub fn build(
        tree: &mut WidgetTree,
        parent: WidgetId,
        draft: Draft,
        clients: Vec<McpClient>,
        home: Option<PathBuf>,
        data: Option<PathBuf>,
        wake: Option<oxide_ui::Waker>,
    ) -> Self {
        let mut p = Self {
            parent,
            draft,
            clients_state: vec![(false, false); clients.len()],
            clients,
            home,
            data,
            reqs: Rc::default(),
            consent: None,
            naming: None,
            status: None,
            shown: None,
            tokens: Tokens::default(),
            probe: Default::default(),
            probing: false,
            probed: None,
            offset: oxide_ui::local_utc_offset(),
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
        let (clients, home, data, out, wake) = (
            self.clients.clone(),
            self.home.clone(),
            self.data.clone(),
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
            let tokens = data
                .as_deref()
                .map(crate::mcp_tokens::load)
                .unwrap_or_default();
            if let Ok(mut o) = out.lock() {
                *o = Some((states, tokens));
            }
            if let Some(w) = wake {
                w.wake();
            }
        });
    }

    /// Read again at once (after a change).
    fn reprobe(&mut self) {
        self.probing = false;
        *self.probe.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.start_probe();
    }

    /// The worker's answer taken; another read started if it's time.
    fn take_probe(&mut self) {
        if let Some((states, tokens)) = self.probe.lock().ok().and_then(|mut o| o.take()) {
            self.clients_state = states;
            self.tokens = tokens;
            self.probing = false;
        }
        if !self.probing && self.probed.is_none_or(|t| t.elapsed() >= PROBE_EVERY) {
            self.start_probe();
        }
    }

    /// The clients set up by hand (copied configurations), not the ones
    /// Auto-Configure knows.
    fn manual_clients(&self) -> Vec<&ClientToken> {
        self.tokens
            .listed()
            .filter(|c| !self.clients.iter().any(|k| k.id == c.id))
            .collect()
    }

    /// The tokens' rows as shown (their details at this minute).
    fn token_rows(&self) -> Vec<String> {
        let now = crate::mcp_tokens::now();
        self.tokens
            .listed()
            .map(|c| {
                format!(
                    "{}:{}:{:?}:{}",
                    c.id,
                    c.name,
                    c.kind,
                    token_detail(c, now, self.offset)
                )
            })
            .collect()
    }

    /// What the page shows, besides text fields being typed in.
    fn key(&self) -> String {
        let s = self.draft.0.borrow();
        format!(
            "{}|{}|{}|{}|{}|{:?}|{:?}|{:?}|{:?}",
            s.text(agent_pages::DISABLED_TOOLS_KEY),
            s.bool(agent_pages::ROUTER_KEY),
            s.bool(ENABLED_KEY),
            s.bool(crate::ide_tools::BRAVE_KEY),
            s.bool(agent_pages::BANNER_KEY),
            crate::mcp_server::running_port(),
            self.clients_state,
            self.token_rows(),
            self.status
        )
    }

    /// A row's buttons: compact, outlined unless `filled`.
    fn button(
        &self,
        tree: &mut WidgetTree,
        line: WidgetId,
        title: &str,
        filled: bool,
        req: ServerReq,
    ) {
        let r = self.reqs.clone();
        let mut b = Button::new(title).size(ButtonSize::Compact);
        if !filled {
            b = b.outlined();
        }
        tree.add_child(line, b.on_click(move |_| r.borrow_mut().push(req.clone())));
    }

    /// A client's row: its name, its state, then its buttons.
    fn client_row(&self, tree: &mut WidgetTree, b: WidgetId, name: &str, state: &str) -> WidgetId {
        let line = tree.add_child(b, Panel::new(row(10.0)));
        tree.add_child(
            line,
            Label::new(name).with_style(Style {
                size: Size {
                    width: Dimension::length(130.0),
                    height: Dimension::auto(),
                },
                flex_shrink: 0.0,
                ..Default::default()
            }),
        );
        tree.add_child(
            line,
            Label::new(state)
                .elide()
                .color(theme::UI_TEXT_SECONDARY)
                .with_style(Style {
                    flex_grow: 1.0,
                    flex_shrink: 1.0,
                    ..Default::default()
                }),
        );
        line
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
            "MCP clients on this computer (coding agents' command-line tools, and others) can use the IDE's tools: its problems, symbols, refactorings, builds, runs and Terminal, files, search and version control. Each client app has its own token, which you can revoke below; only clients with a valid token connect, and only from this computer.",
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
            "Auto-Configure adds the IDE's server to a client's own settings, as `oxide-ide`, and gives the client its own token, kept in OxIDE's data folder: the client starts `oxide mcp --client <its id>`, which connects to the IDE that's running with that token. Restart the client to load it. Revoke cuts a client off until you regenerate its token or configure it again; Regenerate replaces its token; Remove takes the server out of its settings and revokes its token.",
            false,
        );
        let now = crate::mcp_tokens::now();
        for (i, c) in self.clients.iter().enumerate() {
            let (installed, configured) = self.clients_state.get(i).copied().unwrap_or_default();
            let token = self.tokens.get(c.id);
            let state = match (configured, token) {
                (true, Some(t)) => format!(
                    "{} · {}",
                    if t.token.is_some() {
                        "Configured"
                    } else {
                        "Revoked"
                    },
                    token_detail(t, now, self.offset)
                ),
                // Its file names the server, but OxIDE hasn't given it a
                // token: set up with the shared token before per-app
                // tokens, and not moved when that was retired (D-866).
                (true, None) => "Not connected: no token of its own".into(),
                (false, _) if installed => "Not configured".into(),
                (false, _) => "Not installed".into(),
            };
            let line = self.client_row(tree, b, c.name, &state);
            match (configured, token) {
                (true, Some(t)) => {
                    if t.token.is_some() {
                        self.button(tree, line, "Revoke", false, ServerReq::Revoke(c.id.into()));
                    }
                    self.button(
                        tree,
                        line,
                        "Regenerate",
                        false,
                        ServerReq::Regenerate(c.id.into()),
                    );
                    self.button(tree, line, "Remove", false, ServerReq::Configure(i, false));
                }
                (true, None) => {
                    self.button(
                        tree,
                        line,
                        "Auto-Configure",
                        true,
                        ServerReq::Configure(i, true),
                    );
                    self.button(tree, line, "Remove", false, ServerReq::Configure(i, false));
                }
                (false, _) => {
                    self.button(
                        tree,
                        line,
                        "Auto-Configure",
                        true,
                        ServerReq::Configure(i, true),
                    );
                }
            }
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
            "For other clients: the stdio command (`oxide mcp --client <its id>`, which reaches the running IDE), or the Streamable HTTP endpoint with the client's token. You name the client first: it gets its own token.",
            false,
        );
        let copy = tree.add_child(b, Panel::new(row(8.0)));
        for (title, stdio) in [
            ("Copy Stdio Config…", true),
            ("Copy HTTP Stream Config…", false),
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
        for c in self.manual_clients() {
            let state = format!(
                "{} · {}",
                if c.kind == Kind::Http {
                    "HTTP"
                } else {
                    "stdio"
                },
                token_detail(c, now, self.offset)
            );
            let line = self.client_row(tree, b, &c.name, &state);
            if c.token.is_some() {
                self.button(tree, line, "Revoke", false, ServerReq::Revoke(c.id.clone()));
            }
            self.button(
                tree,
                line,
                "Regenerate",
                false,
                ServerReq::Regenerate(c.id.clone()),
            );
            self.button(tree, line, "Remove", false, ServerReq::Forget(c.id.clone()));
        }
        section(tree, b, "Tools");
        let (off, router) = {
            let s = self.draft.0.borrow();
            (
                agent_pages::disabled_tools(&s.text(agent_pages::DISABLED_TOOLS_KEY)),
                s.bool(agent_pages::ROUTER_KEY),
            )
        };
        let r = self.reqs.clone();
        tree.add_child(
            b,
            Toggle::new("Router mode: list only the most used tools", router)
                .on_change(move |_, v| r.borrow_mut().push(ServerReq::Router(v))),
        );
        note(
            tree,
            b,
            &format!(
                "Clients see {} and two more: find_tools, which finds the others by what they do, and call_tool, which calls them. It saves the context every tool's description takes. Tools turned off below aren't offered at all.",
                crate::mcp_server::ROUTER_CORE.join(", ")
            ),
            false,
        );
        let all = crate::agent_tools::remote_list();
        for t in all["tools"].as_array().into_iter().flatten() {
            let Some(name) = t["name"].as_str() else {
                continue;
            };
            let (r, n) = (self.reqs.clone(), name.to_string());
            tree.add_child(
                b,
                Toggle::new(name, !off.contains(name))
                    .on_change(move |_, v| r.borrow_mut().push(ServerReq::Tool(n.clone(), v))),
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

    /// Ask the name of the client a configuration is copied for.
    fn ask_name(
        &mut self,
        tree: &mut WidgetTree,
        stdio: bool,
        text: String,
        problem: Option<&str>,
    ) {
        let shared: Rc<RefCell<String>> = Rc::new(RefCell::new(text.clone()));
        let s2 = shared.clone();
        let content: oxide_ui::kit::widgets::DialogContent = Box::new(move |tree, body| {
            let mut f = TextField::new("Cursor").width(320.0);
            f.set_text(text);
            let id = tree.add_child(
                body,
                f.on_change(move |_, t| *s2.borrow_mut() = t.to_string()),
            );
            tree.set_focus(Some(id));
        });
        let mut lines = vec![
            "Name the app this configuration is for. It gets its own token,",
            "which you can revoke on this page without affecting other apps.",
        ];
        lines.extend(problem);
        let (overlay, choice) = Dialog::show_with(
            tree,
            if stdio {
                "Copy Stdio Config"
            } else {
                "Copy HTTP Stream Config"
            },
            &lines,
            Some(content),
            &["Copy", "Cancel"],
            0,
            1,
        );
        self.naming = Some(Naming {
            overlay,
            choice,
            text: shared,
            stdio,
        });
    }

    /// The client named in the dialog: its token, its configuration
    /// copied.
    fn copy_for(&mut self, tree: &mut WidgetTree, stdio: bool, name: String) -> Option<String> {
        let id = crate::mcp_tokens::slug(&name);
        if id.is_empty() {
            self.ask_name(
                tree,
                stdio,
                name,
                Some("Name it with at least a letter or digit."),
            );
            return None;
        }
        let Some(data) = &self.data else {
            self.status = Some(("There's no data folder to keep the token in.".into(), true));
            return None;
        };
        let kind = if stdio { Kind::Stdio } else { Kind::Http };
        match crate::mcp_tokens::issue(data, &id, name.trim(), kind) {
            Ok(token) => {
                self.status = Some((
                    if stdio {
                        format!("Copied the stdio configuration for {}.", name.trim())
                    } else {
                        format!(
                            "Copied the HTTP configuration for {}, with its token: keep it private.",
                            name.trim()
                        )
                    },
                    false,
                ));
                self.reprobe();
                Some(agent_pages::manual_config(stdio, &id, &token))
            }
            Err(e) => {
                self.status = Some((format!("Couldn't make a token: {e}"), true));
                None
            }
        }
    }

    /// A client's name for messages.
    fn name_of(&self, id: &str) -> String {
        self.tokens
            .get(id)
            .map(|c| c.name.clone())
            .or_else(|| {
                self.clients
                    .iter()
                    .find(|c| c.id == id)
                    .map(|c| c.name.to_string())
            })
            .unwrap_or_else(|| id.to_string())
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
        if let Some(n) = &self.naming {
            let (overlay, choice, stdio) = (n.overlay, n.choice.get(), n.stdio);
            match choice {
                Some(0) => {
                    tree.close_overlay(overlay);
                    let name = self.naming.take().map(|n| n.text.borrow().clone());
                    if let Some(text) = self.copy_for(tree, stdio, name.unwrap_or_default()) {
                        out.push(ServerOutcome::Copy(text));
                    }
                }
                Some(_) => {
                    tree.close_overlay(overlay);
                    self.naming = None;
                }
                None if !tree.is_overlay(overlay) => self.naming = None,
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
                            "Only programs on this computer that have a client's token can connect.",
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
                ServerReq::Router(v) => self.set(agent_pages::ROUTER_KEY, Value::Bool(v)),
                ServerReq::Tool(name, on) => {
                    let mut off = agent_pages::disabled_tools(
                        &self.draft.0.borrow().text(agent_pages::DISABLED_TOOLS_KEY),
                    );
                    if on {
                        off.remove(&name);
                    } else {
                        off.insert(name);
                    }
                    let text = off.into_iter().collect::<Vec<_>>().join(",");
                    self.set(agent_pages::DISABLED_TOOLS_KEY, Value::String(text));
                }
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
                    let done = match &self.data {
                        Some(d) => agent_pages::configure_client_in(c, home, d, on),
                        None => Err("there's no data folder to keep its token in".into()),
                    };
                    self.status = Some(match done {
                        Ok(path) if on => (
                            format!(
                                "{} is configured ({}), with its own token. Restart it to load the server.",
                                c.name,
                                crate::welcome::recent::tilde(&path)
                            ),
                            false,
                        ),
                        Ok(path) => (
                            format!(
                                "Removed the server from {} ({}) and revoked its token.",
                                c.name,
                                crate::welcome::recent::tilde(&path)
                            ),
                            false,
                        ),
                        Err(e) => (format!("Couldn't configure {}: {e}", c.name), true),
                    });
                    // Its state read again at once.
                    self.reprobe();
                }
                ServerReq::Copy(stdio) => self.ask_name(tree, stdio, String::new(), None),
                ServerReq::Revoke(id) | ServerReq::Regenerate(id) | ServerReq::Forget(id)
                    if self.data.is_none() =>
                {
                    self.status = Some((
                        format!("Can't change {id}'s token: there's no data folder."),
                        true,
                    ));
                }
                ServerReq::Revoke(id) => {
                    let name = self.name_of(&id);
                    let data = self.data.clone().unwrap_or_default();
                    self.status = Some(match crate::mcp_tokens::revoke(&data, &id) {
                        Ok(()) => (
                            format!(
                                "Revoked {name}'s token: it can't connect until you regenerate its token or configure it again."
                            ),
                            false,
                        ),
                        Err(e) => (format!("Couldn't revoke {name}'s token: {e}"), true),
                    });
                    self.reprobe();
                }
                ServerReq::Regenerate(id) => {
                    let name = self.name_of(&id);
                    let data = self.data.clone().unwrap_or_default();
                    let http = self.tokens.get(&id).is_some_and(|c| c.kind == Kind::Http);
                    self.status = Some(match crate::mcp_tokens::regenerate(&data, &id) {
                        Ok(token) if http => {
                            out.push(ServerOutcome::Copy(agent_pages::manual_config(
                                false, &id, &token,
                            )));
                            (
                                format!(
                                    "Made {name} a new token and copied its HTTP configuration: give it to {name} and keep it private. The old token no longer works."
                                ),
                                false,
                            )
                        }
                        Ok(_) => (
                            format!(
                                "Made {name} a new token: its `oxide mcp` uses it from its next message. The old token no longer works."
                            ),
                            false,
                        ),
                        Err(e) => (format!("Couldn't make {name} a new token: {e}"), true),
                    });
                    self.reprobe();
                }
                ServerReq::Forget(id) => {
                    let name = self.name_of(&id);
                    let data = self.data.clone().unwrap_or_default();
                    self.status = Some(match crate::mcp_tokens::forget(&data, &id) {
                        Ok(()) => (format!("Removed {name} and revoked its token."), false),
                        Err(e) => (format!("Couldn't remove {name}: {e}"), true),
                    });
                    self.reprobe();
                }
            }
        }
        if self.consent.is_none()
            && self.naming.is_none()
            && self.shown.as_deref() != Some(&self.key())
        {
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
            let v = (!text.is_empty()).then_some(Value::String(text));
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
    Server(Box<ServerPage>),
    Servers(ServersPage),
    Registry(Box<crate::agent_registry::RegistryPage>),
    /// Editor ▸ Intentions (S23).
    Intentions(crate::intentions_page::IntentionsPage),
    /// Editor ▸ Copyright (S23).
    Copyright(crate::copyright_page::CopyrightPage),
    /// Editor ▸ Natural Languages (S23).
    Languages(crate::languages_page::LanguagesPage),
    /// Version Control ▸ Issue Navigation (S24).
    IssueLinks(crate::issue_links_page::IssueLinksPage),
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
            crate::settings_dialog::MCP_SERVER_PAGE => {
                CustomPage::Server(Box::new(ServerPage::build(
                    t,
                    parent,
                    draft,
                    clients,
                    home,
                    self.client_data.clone().or_else(crate::state::data_dir),
                    self.waker.clone(),
                )))
            }
            crate::settings_dialog::AGENT_MCP_PAGE => {
                CustomPage::Servers(ServersPage::build(t, parent, draft))
            }
            crate::languages_page::PAGE => {
                CustomPage::Languages(crate::languages_page::LanguagesPage::build(
                    t,
                    parent,
                    draft.0,
                    // Where spelling reads them from.
                    crate::state::data_dir(),
                    self.waker.clone(),
                ))
            }
            crate::issue_links::PAGE => CustomPage::IssueLinks(
                crate::issue_links_page::IssueLinksPage::build(t, parent, draft.0),
            ),
            crate::copyright::PAGE => CustomPage::Copyright(
                crate::copyright_page::CopyrightPage::build(t, parent, draft.0),
            ),
            crate::intentions_page::PAGE => {
                CustomPage::Intentions(crate::intentions_page::IntentionsPage::build(
                    t,
                    parent,
                    draft.0,
                    self.intention_catalogue.clone(),
                    Some(self.syntax.code_styler()),
                ))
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
        let scope = self.settings_dialog.current_scope();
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
            CustomPage::Intentions(p) => p.sync(t),
            CustomPage::Languages(p) => p.sync(t),
            CustomPage::IssueLinks(p) => p.sync(t),
            CustomPage::Copyright(p) => {
                p.set_scope(t, scope);
                p.sync(t)
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp_tokens;
    use serde_json::json;

    fn texts(tree: &mut WidgetTree, id: WidgetId, out: &mut Vec<String>) {
        if let Some(l) = tree.get_mut_quiet::<Label>(id) {
            out.push(l.text().to_string());
        }
        if let Some(b) = tree.get_mut_quiet::<Button>(id) {
            out.push(format!("[{}]", b.title()));
        }
        for c in tree.children(id).to_vec() {
            texts(tree, c, out);
        }
    }

    /// The labels and buttons of the row whose name is `name`.
    fn row_of(tree: &mut WidgetTree, root: WidgetId, name: &str) -> Vec<String> {
        let mut all = Vec::new();
        texts(tree, root, &mut all);
        let Some(i) = all.iter().position(|t| t == name) else {
            panic!("no row {name}: {all:?}");
        };
        all[i + 1..].iter().take(4).cloned().collect()
    }

    /// The worker's read waited for, then a frame.
    fn settle(page: &mut ServerPage, tree: &mut WidgetTree) -> Vec<ServerOutcome> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(10);
        let mut out = page.sync(tree);
        while page.probing && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(5));
            out.extend(page.sync(tree));
        }
        out
    }

    fn client() -> McpClient {
        McpClient {
            id: "client",
            name: "Client",
            programs: &["client"],
            config_path: |h| h.join("client.json"),
            installed: |_| true,
            edit: |t, e| {
                let v = e.map(|e| json!({ "command": e.command, "args": e.args }));
                agent_pages::json_set(t, &["mcpServers"], agent_pages::CLIENT_SERVER_NAME, v)
            },
            has: |t, n| agent_pages::json_has(t, &["mcpServers"], n),
        }
    }

    /// Settings ▸ Tools ▸ MCP Server lists each client's token (D-778):
    /// configured, revoked and hand-made clients, and one configured
    /// without a token of its own (D-866), with Revoke, Regenerate and
    /// Remove doing what they say; never OxIDE's own sessions (D-867).
    #[test]
    fn the_server_page_lists_clients_tokens() {
        let home = std::env::temp_dir().join(format!("oxide-page-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let data = home.join("data");
        std::fs::create_dir_all(&data).unwrap();
        // Configured with the shared token, and not moved when it was
        // retired: the old entry, no token of its own.
        std::fs::write(
            home.join("client.json"),
            r#"{"mcpServers": {"oxide-ide": {"command": "oxide", "args": ["mcp"]}}}"#,
        )
        .unwrap();
        // What D-777 kept for OxIDE's sessions: never listed.
        std::fs::write(
            data.join(mcp_tokens::FILE),
            format!(
                r#"{{"clients": [{{"id": "{}", "name": "OxIDE's agent sessions", "kind": "stdio", "token": "{}", "created": 1}}]}}"#,
                mcp_tokens::SESSION_CLIENT,
                "ef".repeat(32)
            ),
        )
        .unwrap();
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let draft = Draft(Rc::new(RefCell::new(crate::settings::Settings::default())));
        let mut page = ServerPage::build(
            &mut tree,
            root,
            draft,
            vec![client()],
            Some(home.clone()),
            Some(data.clone()),
            None,
        );
        settle(&mut page, &mut tree);
        let row = row_of(&mut tree, root, "Client");
        assert!(
            row[0].starts_with("Not connected: no token of its own"),
            "{row:?}"
        );
        assert!(row.contains(&"[Auto-Configure]".to_string()), "{row:?}");
        let mut all = Vec::new();
        texts(&mut tree, root, &mut all);
        assert!(
            !all.iter().any(|t| t.contains("OxIDE's agent sessions")
                || t.contains("Before Per-App")
                || t.contains("Earlier clients")),
            "{all:?}"
        );

        // Configured again: its own token, set up just now.
        page.reqs.borrow_mut().push(ServerReq::Configure(0, true));
        settle(&mut page, &mut tree);
        let row = row_of(&mut tree, root, "Client");
        assert!(
            row[0].starts_with("Configured · Set up moments ago · not used yet"),
            "{row:?}"
        );
        assert_eq!(&row[1..4], ["[Revoke]", "[Regenerate]", "[Remove]"]);
        let token = mcp_tokens::token_for(&data, Some("client")).unwrap();

        // Revoked: listed as such, Regenerate and Remove left.
        page.reqs
            .borrow_mut()
            .push(ServerReq::Revoke("client".into()));
        settle(&mut page, &mut tree);
        let row = row_of(&mut tree, root, "Client");
        assert!(row[0].starts_with("Revoked"), "{row:?}");
        assert_eq!(&row[1..3], ["[Regenerate]", "[Remove]"]);
        assert!(mcp_tokens::token_for(&data, Some("client")).is_err());
        page.reqs
            .borrow_mut()
            .push(ServerReq::Regenerate("client".into()));
        settle(&mut page, &mut tree);
        let new = mcp_tokens::token_for(&data, Some("client")).unwrap();
        assert_ne!(new, token);

        // Copy HTTP Stream Config…: named first, then copied with the
        // named client's own token, and listed.
        page.reqs.borrow_mut().push(ServerReq::Copy(false));
        settle(&mut page, &mut tree);
        let n = page.naming.as_ref().expect("the name is asked");
        *n.text.borrow_mut() = "My Editor".into();
        n.choice.set(Some(0));
        let out = settle(&mut page, &mut tree);
        let theirs = mcp_tokens::token_for(&data, Some("my-editor")).unwrap();
        let [ServerOutcome::Copy(copied)] = out.as_slice() else {
            panic!("{out:?}");
        };
        assert!(copied.contains(&format!("Bearer {theirs}")), "{copied}");
        let row = row_of(&mut tree, root, "My Editor");
        assert!(row[0].starts_with("HTTP · Set up"), "{row:?}");
        // Regenerating an HTTP client copies its new configuration.
        page.reqs
            .borrow_mut()
            .push(ServerReq::Regenerate("my-editor".into()));
        let out = settle(&mut page, &mut tree);
        let again = mcp_tokens::token_for(&data, Some("my-editor")).unwrap();
        assert!(matches!(out.as_slice(), [ServerOutcome::Copy(c)] if c.contains(&again)));
        page.reqs
            .borrow_mut()
            .push(ServerReq::Forget("my-editor".into()));
        settle(&mut page, &mut tree);
        let mut all = Vec::new();
        texts(&mut tree, root, &mut all);
        assert!(!all.contains(&"My Editor".to_string()));
        assert!(mcp_tokens::token_for(&data, Some("my-editor")).is_err());

        // Remove: unconfigured and revoked.
        page.reqs.borrow_mut().push(ServerReq::Configure(0, false));
        settle(&mut page, &mut tree);
        let row = row_of(&mut tree, root, "Client");
        assert_eq!(row[0], "Not configured", "{row:?}");
        assert!(mcp_tokens::token_for(&data, Some("client")).is_err());
        let _ = std::fs::remove_dir_all(&home);
    }
}
