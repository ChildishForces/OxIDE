//! The Language Services tool window (D-1120): every language server,
//! and what each said. IntelliJ keeps a server's log so one that stops
//! can be understood; this is OxIDE's.
//!
//! It's the Services window's tree and details (D-896) with one provider,
//! [`LanguageServers`], fed by the workbench each frame from
//! [`crate::analysis::Analysis::servers`]:
//!
//! - **The tree:** a node per server, its language's icon, its name and
//!   version, and how it's doing (red when it failed or stopped by itself
//!   lately).
//! - **Log:** what it wrote to its standard error, what it said through
//!   `window/logMessage` and `window/showMessage` (with their level), and
//!   OxIDE's own lines about it (started, with its command line, folder
//!   and process; stopped; how its process ended; why it didn't start),
//!   each with the time. It follows as lines arrive, and lasts across
//!   restarts ([`oxide_lsp::ServerLog`]).
//! - **Messages:** the JSON-RPC both ways, once tracing is turned on
//!   (off by default: it costs).
//! - **Details:** its name, state, command, folder, language and process.
//! - **Actions:** Restart, Stop, Clear Log, Settings (its language's page)
//!   on the toolbar; those and Copy Log and the trace switch in the
//!   node's menu.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use oxide_lsp::{LogKind, LogLine, ServerLog};
use oxide_render::Icon;
use oxide_ui::Waker;
use oxide_ui::kit::WidgetTree;
use oxide_ui::theme;

use crate::analysis::{ServerInfo, ServerState};
use crate::console::{ConsoleDoc, Kind};
use crate::services_window::{
    ServiceAction, ServiceNode, ServiceProvider, ServiceRequest, ServiceTab,
};

/// The tool window's id.
pub const ID: &str = "languageServices";

/// Its toggle action.
pub fn action() -> oxide_ui::kit::Action {
    oxide_ui::kit::Action::new("toolwindow.languageServices")
}

/// A server's node key.
pub fn key(server: usize) -> String {
    format!("server:{server}")
}

fn server_of(key: &str) -> Option<usize> {
    key.strip_prefix("server:")?.parse().ok()
}

/// What the window asks of the workbench.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    Restart(usize),
    Stop(usize),
    /// Its language's settings.
    Settings(usize),
}

/// What the workbench and the provider share.
#[derive(Default)]
pub struct Shared {
    servers: Vec<ServerInfo>,
    icons: Vec<Icon>,
    pids: Vec<Option<u32>>,
    /// The servers changed since the provider looked.
    changed: bool,
    pub asks: Vec<Ask>,
}

impl Shared {
    /// The servers now, each with its icon and process (when they changed).
    pub fn set(&mut self, servers: Vec<ServerInfo>, icons: Vec<Icon>, pids: Vec<Option<u32>>) {
        self.servers = servers;
        self.icons = icons;
        self.pids = pids;
        self.changed = true;
    }

    pub fn servers(&self) -> &[ServerInfo] {
        &self.servers
    }

    pub fn pids(&self) -> &[Option<u32>] {
        &self.pids
    }
}

/// A console following a log: the next line to read.
struct Follow {
    doc: Rc<RefCell<ConsoleDoc>>,
    seq: u64,
}

/// The provider.
pub struct LanguageServers {
    shared: Rc<RefCell<Shared>>,
    /// Each server's Log and Messages consoles, made when first shown.
    logs: HashMap<usize, Follow>,
    traces: HashMap<usize, Follow>,
    /// The server whose details show, and its state when they were made.
    showing: Option<usize>,
    shown_as: Option<(ServerState, String, bool, Option<u32>)>,
    /// Asked again (tracing switched).
    again: bool,
    requests: Vec<ServiceRequest>,
}

impl LanguageServers {
    pub fn new(shared: Rc<RefCell<Shared>>) -> Self {
        Self {
            shared,
            logs: HashMap::new(),
            traces: HashMap::new(),
            showing: None,
            shown_as: None,
            again: false,
            requests: Vec::new(),
        }
    }

    fn log(&self, s: usize) -> Option<ServerLog> {
        Some(self.shared.borrow().servers.get(s)?.log.clone())
    }

    /// What `s`'s details show, to tell when they're stale.
    fn look(&self, s: usize) -> Option<(ServerState, String, bool, Option<u32>)> {
        let sh = self.shared.borrow();
        let info = sh.servers.get(s)?;
        Some((
            info.state,
            info.name.clone(),
            info.log.tracing(),
            sh.pids.get(s).copied().flatten(),
        ))
    }
}

/// A log line as the console shows it: its time, its level, the text.
fn line_text(l: &LogLine, offset: i64) -> (Kind, String) {
    let at = crate::git_console::clock(l.at, offset);
    match l.kind {
        LogKind::Stderr => (Kind::Out, format!("{at}  {}", l.text)),
        LogKind::Message(level) => {
            let (kind, tag) = match level {
                1 => (Kind::Err, "[Error]"),
                2 => (Kind::Out, "[Warn] "),
                3 => (Kind::Out, "[Info] "),
                5 => (Kind::Out, "[Debug]"),
                _ => (Kind::Out, "[Log]  "),
            };
            (kind, format!("{at}  {tag} {}", l.text))
        }
        LogKind::Ide => (
            if l.error { Kind::Err } else { Kind::System },
            format!("{at}  {}", l.text),
        ),
        LogKind::Sent => (Kind::System, format!("{at}  → {}", l.text)),
        LogKind::Received => (Kind::Out, format!("{at}  ← {}", l.text)),
    }
}

/// Read what's new in `log` into the Log (and Messages) consoles.
fn catch_up(log: &ServerLog, out: &mut Follow, traces: bool, offset: i64) {
    let (lines, next) = log.since(out.seq);
    out.seq = next;
    if lines.is_empty() {
        return;
    }
    let mut doc = out.doc.borrow_mut();
    for l in lines.iter().filter(|l| l.kind.is_trace() == traces) {
        let (kind, text) = line_text(l, offset);
        doc.write(&text, kind);
        doc.write("\n", kind);
    }
}

fn follow(log: &ServerLog, traces: bool) -> Follow {
    let mut f = Follow {
        doc: Rc::new(RefCell::new(ConsoleDoc::default())),
        seq: 0,
    };
    catch_up(log, &mut f, traces, i64::from(oxide_ui::local_utc_offset()));
    f
}

impl ServiceProvider for LanguageServers {
    fn start(&mut self, _waker: Waker) {}

    fn nodes(&mut self) -> Option<Vec<ServiceNode>> {
        let mut sh = self.shared.borrow_mut();
        if !std::mem::take(&mut sh.changed) {
            return None;
        }
        // Labels kept apart (the tree keys rows by them): a second server
        // of a name says its folder.
        let mut seen: HashMap<String, usize> = HashMap::new();
        Some(
            sh.servers
                .iter()
                .enumerate()
                .map(|(i, s)| {
                    let n = seen.entry(s.name.clone()).or_default();
                    *n += 1;
                    let label = if *n == 1 {
                        s.name.clone()
                    } else {
                        format!("{} ({})", s.name, crate::services::shown(&s.root))
                    };
                    let color = match (s.problem.is_some(), s.state) {
                        (true, _) | (_, ServerState::Failed) => Some(theme::ERROR.into()),
                        (_, ServerState::Ready) => Some(theme::SUCCESS.into()),
                        _ => None,
                    };
                    ServiceNode {
                        key: key(i),
                        label,
                        detail: Some(s.detail.clone()),
                        detail_color: color,
                        icon: sh.icons.get(i).cloned(),
                        children: Vec::new(),
                    }
                })
                .collect(),
        )
    }

    fn actions(&self, key: &str) -> Vec<ServiceAction> {
        let Some(s) = server_of(key) else {
            return Vec::new();
        };
        let sh = self.shared.borrow();
        let Some(info) = sh.servers.get(s) else {
            return Vec::new();
        };
        let running = !matches!(info.state, ServerState::Failed | ServerState::Stopped);
        let tracing = info.log.tracing();
        vec![
            ServiceAction::new("restart", if running { "Restart" } else { "Start" })
                .icon(oxide_ui::icons::run_restart())
                .toolbar(),
            ServiceAction::new("stop", "Stop")
                .icon(oxide_ui::icons::run_stop())
                .toolbar()
                .enabled(running),
            ServiceAction::new("clear", "Clear Log")
                .icon(oxide_ui::icons::general_delete())
                .toolbar(),
            ServiceAction::new("settings", "Settings")
                .icon(oxide_ui::icons::general_settings())
                .toolbar(),
            ServiceAction::new("copy", "Copy Log").separator(),
            ServiceAction::new(
                "trace",
                if tracing {
                    "Stop Tracing Messages"
                } else {
                    "Trace Messages"
                },
            ),
        ]
    }

    fn perform(&mut self, _tree: &mut WidgetTree, key: &str, action: &str) {
        let Some(s) = server_of(key) else { return };
        let Some(log) = self.log(s) else { return };
        match action {
            "restart" => self.shared.borrow_mut().asks.push(Ask::Restart(s)),
            "stop" => self.shared.borrow_mut().asks.push(Ask::Stop(s)),
            "settings" => self.shared.borrow_mut().asks.push(Ask::Settings(s)),
            "clear" => {
                log.clear();
                for f in [self.logs.get_mut(&s), self.traces.get_mut(&s)]
                    .into_iter()
                    .flatten()
                {
                    f.doc.borrow_mut().clear();
                    f.seq = log.seq();
                }
            }
            "copy" => {
                let offset = i64::from(oxide_ui::local_utc_offset());
                let text: Vec<String> = log
                    .lines()
                    .iter()
                    .filter(|l| !l.kind.is_trace())
                    .map(|l| line_text(l, offset).1)
                    .collect();
                self.requests.push(ServiceRequest::Copy(text.join("\n")));
                self.requests
                    .push(ServiceRequest::Notice("The log was copied".into()));
            }
            "trace" => {
                log.set_tracing(!log.tracing());
                self.again = true;
            }
            _ => {}
        }
    }

    fn details(&mut self, key: &str) -> Vec<ServiceTab> {
        let Some(s) = server_of(key) else {
            return Vec::new();
        };
        let Some(log) = self.log(s) else {
            return Vec::new();
        };
        self.showing = Some(s);
        self.shown_as = self.look(s);
        let log_doc = self
            .logs
            .entry(s)
            .or_insert_with(|| follow(&log, false))
            .doc
            .clone();
        let messages = if log.tracing() {
            ServiceTab::Log {
                title: "Messages".into(),
                doc: self
                    .traces
                    .entry(s)
                    .or_insert_with(|| follow(&log, true))
                    .doc
                    .clone(),
            }
        } else {
            ServiceTab::Message {
                title: "Messages".into(),
                heading: "Messages aren't traced".into(),
                text: "Trace every JSON-RPC message between OxIDE and this server, both ways, to see what it was asked and what it answered. Tracing costs a little while it's on.".into(),
                buttons: vec![("trace".into(), "Trace Messages".into())],
                detail: String::new(),
            }
        };
        let sh = self.shared.borrow();
        let info = &sh.servers[s];
        let pid = sh
            .pids
            .get(s)
            .copied()
            .flatten()
            .map_or_else(|| "—".to_string(), |p| p.to_string());
        let rows = vec![
            vec!["Name".into(), info.name.clone()],
            vec!["State".into(), info.detail.clone()],
            vec!["Command".into(), info.command.clone()],
            vec!["Folder".into(), info.root.display().to_string()],
            vec!["Language".into(), info.language.to_string()],
            vec!["Process ID".into(), pid],
            vec![
                "Messages".into(),
                if info.log.tracing() {
                    "Traced"
                } else {
                    "Not traced"
                }
                .into(),
            ],
        ];
        vec![
            ServiceTab::Log {
                title: "Log".into(),
                doc: log_doc,
            },
            messages,
            ServiceTab::Table {
                title: "Details".into(),
                columns: vec!["Property".into(), "Value".into()],
                rows,
            },
        ]
    }

    fn details_changed(&mut self) -> bool {
        let stale = self.showing.is_some_and(|s| self.look(s) != self.shown_as);
        std::mem::take(&mut self.again) || stale
    }

    /// Each frame: what's new in every log made into a console, and a
    /// wake as lines arrive for the one showing.
    fn poll(&mut self, _tree: &mut WidgetTree) {
        let offset = i64::from(oxide_ui::local_utc_offset());
        let sh = self.shared.borrow();
        for (i, info) in sh.servers.iter().enumerate() {
            info.log.set_watched(self.showing == Some(i));
            if let Some(f) = self.logs.get_mut(&i) {
                catch_up(&info.log, f, false, offset);
            }
            if let Some(f) = self.traces.get_mut(&i) {
                catch_up(&info.log, f, true, offset);
            }
        }
    }

    fn take_requests(&mut self) -> Vec<ServiceRequest> {
        std::mem::take(&mut self.requests)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(log: &ServerLog, state: ServerState) -> ServerInfo {
        ServerInfo {
            name: "ty 0.1".into(),
            root: "/p".into(),
            state,
            detail: "Exited".into(),
            command: "ty".into(),
            language: "python",
            extensions: vec!["py"],
            icon: None,
            problem: Some("ty: Exited".into()),
            log: log.clone(),
        }
    }

    #[test]
    fn a_servers_log_shows_and_follows() {
        let log = ServerLog::new();
        log.push(LogKind::Ide, "Started ty server in /p (process 7)");
        log.push(LogKind::Stderr, "panicked at src/main.rs:3");
        log.error("Exited (exit code 101)");
        let shared = Rc::new(RefCell::new(Shared::default()));
        shared.borrow_mut().set(
            vec![info(&log, ServerState::Failed)],
            vec![oxide_ui::icons::general_settings().clone()],
            vec![None],
        );
        let mut p = LanguageServers::new(shared.clone());
        let nodes = p.nodes().unwrap();
        assert_eq!(nodes[0].label, "ty 0.1");
        assert_eq!(nodes[0].detail.as_deref(), Some("Exited"));
        assert!(p.nodes().is_none());
        let tabs = p.details(&key(0));
        let titles: Vec<&str> = tabs.iter().map(ServiceTab::title).collect();
        assert_eq!(titles, ["Log", "Messages", "Details"]);
        let ServiceTab::Log { doc, .. } = &tabs[0] else {
            panic!()
        };
        let text = doc.borrow().lines.join("\n");
        assert!(text.contains("Started ty server"), "{text}");
        assert!(text.contains("panicked at src/main.rs:3"), "{text}");
        assert!(text.contains("Exited (exit code 101)"), "{text}");
        // New lines follow, and the one shown is watched.
        log.push(LogKind::Message(1), "no python found");
        let mut tree = WidgetTree::new();
        p.poll(&mut tree);
        assert!(log.watched());
        let text = doc.borrow().lines.join("\n");
        assert!(text.contains("[Error] no python found"), "{text}");
        // Tracing: asked again, Messages then a console.
        assert!(!p.details_changed());
        p.perform(&mut tree, &key(0), "trace");
        assert!(log.tracing());
        assert!(p.details_changed());
        let tabs = p.details(&key(0));
        assert!(matches!(tabs[1], ServiceTab::Log { .. }));
        // Clear empties it; Restart and Stop go to the workbench.
        p.perform(&mut tree, &key(0), "clear");
        assert!(doc.borrow().lines.iter().all(|l| l.is_empty()));
        assert!(log.lines().is_empty());
        p.perform(&mut tree, &key(0), "restart");
        p.perform(&mut tree, &key(0), "stop");
        assert_eq!(shared.borrow().asks, [Ask::Restart(0), Ask::Stop(0)]);
        // A failed one starts rather than restarts, and can't stop.
        let a = p.actions(&key(0));
        assert_eq!(a[0].title, "Start");
        assert!(!a[1].enabled);
    }
}
