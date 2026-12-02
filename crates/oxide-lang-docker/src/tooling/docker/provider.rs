//! Docker in the Services window (D-896), as RustRover's Docker node: the
//! connection, then its containers, images, networks and volumes.
//!
//! - A worker thread runs `docker`: the lists (a snapshot), what's asked
//!   (start, stop, delete…) and `docker inspect` for the selected node.
//! - `docker events` is followed on a thread of its own: anything that
//!   happens (a container started from a terminal, an image pulled) makes
//!   the worker list again, so the tree follows Docker without polling.
//!   When the daemon isn't running it's tried again every few seconds.
//! - The selected container's log is followed (`docker logs -f`) into a
//!   console the Log tab shows.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use oxide_render::Icon;
use oxide_ui::Waker;
use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_workbench::console::{ConsoleDoc, Kind};
use oxide_workbench::services_window::{
    ServiceAction, ServiceNode, ServiceProvider, ServiceRequest, ServiceTab,
};
use oxide_workbench::settings::Settings;

use super::cli::{self, Docker, Inspected, Snapshot};

pub const PAGE: &str = "Build, Execution, Deployment/Docker";

fn icon(svg: &[u8]) -> Icon {
    Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

struct Icons {
    docker: Icon,
    container: Icon,
    running: Icon,
    image: Icon,
    network: Icon,
    volume: Icon,
}

impl Icons {
    fn new() -> Self {
        Self {
            docker: icon(include_bytes!("../../../icons/docker.svg")),
            container: icon(include_bytes!("../../../icons/container.svg")),
            running: icon(include_bytes!("../../../icons/containerRunning.svg")),
            image: icon(include_bytes!("../../../icons/image.svg")),
            network: icon(include_bytes!("../../../icons/network.svg")),
            volume: icon(include_bytes!("../../../icons/volume.svg")),
        }
    }
}

/// Work for the worker.
enum Job {
    Refresh,
    /// `docker <args>`, then list again; `what` names it in an error.
    Run {
        args: Vec<String>,
        what: String,
    },
    /// `docker <args>` for a node's details.
    Inspect {
        key: String,
        args: Vec<String>,
    },
}

/// What comes back.
enum Out {
    Snapshot(Result<Snapshot, String>),
    Failed(String),
    Inspected(String, Inspected),
    /// A line of a container's log (its id; standard error?).
    Log(String, String, bool),
}

/// Something waiting for the user's yes.
struct Confirm {
    dialog: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    args: Vec<String>,
    what: String,
}

/// A container's log being followed.
struct Following {
    id: String,
    doc: Rc<RefCell<ConsoleDoc>>,
    stop: Arc<AtomicBool>,
}

pub struct DockerProvider {
    icons: Icons,
    docker: Arc<Mutex<Option<Docker>>>,
    jobs: Option<Sender<Job>>,
    out_tx: Sender<Out>,
    out: Receiver<Out>,
    waker: Option<Waker>,
    /// The last snapshot, or why there's none (`None`: not listed yet).
    snapshot: Option<Result<Snapshot, String>>,
    changed: bool,
    inspected: HashMap<String, Inspected>,
    details_dirty: bool,
    selected: Option<String>,
    log: Option<Following>,
    requests: Vec<ServiceRequest>,
    confirm: Option<Confirm>,
    stop_events: Arc<AtomicBool>,
}

impl Default for DockerProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl DockerProvider {
    pub fn new() -> Self {
        let (out_tx, out) = channel();
        Self {
            icons: Icons::new(),
            docker: Arc::default(),
            jobs: None,
            out_tx,
            out,
            waker: None,
            snapshot: None,
            changed: true,
            inspected: HashMap::new(),
            details_dirty: false,
            selected: None,
            log: None,
            requests: Vec::new(),
            confirm: None,
            stop_events: Arc::default(),
        }
    }

    fn send(&self, job: Job) {
        if let Some(j) = &self.jobs {
            let _ = j.send(job);
        }
    }

    fn run(&self, args: &[&str], what: &str) {
        self.send(Job::Run {
            args: args.iter().map(|s| s.to_string()).collect(),
            what: what.to_string(),
        });
    }

    /// The worker, and the events follower (again with new settings).
    fn start_threads(&mut self) {
        let Some(waker) = self.waker.clone() else {
            return;
        };
        self.stop_events.store(true, Ordering::Relaxed);
        let stop = Arc::new(AtomicBool::new(false));
        self.stop_events = stop.clone();
        let (tx, rx) = channel::<Job>();
        let (docker, out, w) = (self.docker.clone(), self.out_tx.clone(), waker.clone());
        let worker_stop = stop.clone();
        std::thread::Builder::new()
            .name("docker".into())
            .spawn(move || worker(rx, docker, out, w, worker_stop))
            .expect("spawn docker worker");
        let (docker, jobs) = (self.docker.clone(), tx.clone());
        std::thread::Builder::new()
            .name("docker-events".into())
            .spawn(move || events(docker, jobs, stop))
            .expect("spawn docker events");
        let _ = tx.send(Job::Refresh);
        self.jobs = Some(tx);
    }

    /// Follow container `id`'s log into a new console.
    fn follow(&mut self, id: &str) {
        if self.log.as_ref().is_some_and(|l| l.id == id) {
            return;
        }
        if let Some(l) = self.log.take() {
            l.stop.store(true, Ordering::Relaxed);
        }
        let Some(docker) = self.docker.lock().unwrap().clone() else {
            return;
        };
        let stop = Arc::new(AtomicBool::new(false));
        let (s, out, waker, cid) = (
            stop.clone(),
            self.out_tx.clone(),
            self.waker.clone(),
            id.to_string(),
        );
        std::thread::Builder::new()
            .name("docker-logs".into())
            .spawn(move || {
                let _ = docker.stream(&["logs", "-f", "--tail", "2000", &cid], &s, |line, err| {
                    if out.send(Out::Log(cid.clone(), line, err)).is_err() {
                        return false;
                    }
                    if let Some(w) = &waker {
                        w.wake();
                    }
                    true
                });
            })
            .expect("spawn docker logs");
        self.log = Some(Following {
            id: id.to_string(),
            doc: Rc::default(),
            stop,
        });
    }

    fn snap(&self) -> Option<&Snapshot> {
        self.snapshot.as_ref()?.as_ref().ok()
    }

    fn container(&self, id: &str) -> Option<&cli::Container> {
        self.snap()?.containers.iter().find(|c| c.id == id)
    }

    fn ask(
        &mut self,
        tree: &mut WidgetTree,
        title: &str,
        message: &str,
        args: Vec<&str>,
        what: &str,
    ) {
        let (dialog, choice) =
            Dialog::show_with(tree, title, &[message], None, &["Delete", "Cancel"], 0, 1);
        self.confirm = Some(Confirm {
            dialog,
            choice,
            args: args.into_iter().map(str::to_string).collect(),
            what: what.to_string(),
        });
    }

    fn tree(&self) -> Vec<ServiceNode> {
        let mut root = ServiceNode {
            key: "docker".into(),
            label: "Docker".into(),
            icon: Some(self.icons.docker.clone()),
            ..Default::default()
        };
        match &self.snapshot {
            None => root.detail = Some("Connecting…".into()),
            Some(Err(e)) => {
                root.detail = Some(first_line(e).to_string());
                root.detail_color = Some(theme::ERROR.into());
            }
            Some(Ok(s)) => {
                root.detail = Some(if s.context.is_empty() {
                    format!("Docker {}", s.version)
                } else {
                    format!("{} · Docker {}", s.context, s.version)
                });
                let containers = s
                    .containers
                    .iter()
                    .map(|c| ServiceNode {
                        key: format!("c/{}", c.id),
                        label: c.name.clone(),
                        detail: Some(c.status.clone()),
                        detail_color: match c.state.as_str() {
                            "running" => Some(theme::SUCCESS.into()),
                            "restarting" | "paused" => Some(theme::WARNING.into()),
                            _ => None,
                        },
                        icon: Some(if c.running() {
                            self.icons.running.clone()
                        } else {
                            self.icons.container.clone()
                        }),
                        children: Vec::new(),
                    })
                    .collect::<Vec<_>>();
                let images = s
                    .images
                    .iter()
                    .map(|i| ServiceNode {
                        key: format!("i/{}/{}", i.id, i.label()),
                        label: i.label(),
                        detail: Some(i.size.clone()),
                        icon: Some(self.icons.image.clone()),
                        ..Default::default()
                    })
                    .collect::<Vec<_>>();
                let networks = s
                    .networks
                    .iter()
                    .map(|n| ServiceNode {
                        key: format!("n/{}", n.id),
                        label: n.name.clone(),
                        detail: Some(n.driver.clone()),
                        icon: Some(self.icons.network.clone()),
                        ..Default::default()
                    })
                    .collect::<Vec<_>>();
                let volumes = s
                    .volumes
                    .iter()
                    .map(|v| ServiceNode {
                        key: format!("v/{}", v.name),
                        label: v.name.clone(),
                        detail: Some(v.driver.clone()),
                        icon: Some(self.icons.volume.clone()),
                        ..Default::default()
                    })
                    .collect::<Vec<_>>();
                let running = s.containers.iter().filter(|c| c.running()).count();
                let group = |key: &str, label: &str, detail: String, children: Vec<ServiceNode>| {
                    ServiceNode {
                        key: key.into(),
                        label: label.into(),
                        detail: Some(detail),
                        children,
                        ..Default::default()
                    }
                };
                root.children = vec![
                    group(
                        "docker/containers",
                        "Containers",
                        if running > 0 {
                            format!("{} · {running} running", s.containers.len())
                        } else {
                            s.containers.len().to_string()
                        },
                        containers,
                    ),
                    group(
                        "docker/images",
                        "Images",
                        s.images.len().to_string(),
                        images,
                    ),
                    group(
                        "docker/networks",
                        "Networks",
                        s.networks.len().to_string(),
                        networks,
                    ),
                    group(
                        "docker/volumes",
                        "Volumes",
                        s.volumes.len().to_string(),
                        volumes,
                    ),
                ];
            }
        }
        vec![root]
    }
}

fn first_line(s: &str) -> &str {
    s.lines().next().unwrap_or(s)
}

/// The image's id in a key (`i/<id>/<label>`).
fn image_id(key: &str) -> Option<&str> {
    let rest = key.strip_prefix("i/")?;
    Some(rest.split_once('/').map_or(rest, |(id, _)| id))
}

fn worker(
    rx: Receiver<Job>,
    docker: Arc<Mutex<Option<Docker>>>,
    out: Sender<Out>,
    waker: Waker,
    stop: Arc<AtomicBool>,
) {
    while let Ok(job) = rx.recv() {
        if stop.load(Ordering::Relaxed) {
            return;
        }
        let Some(d) = docker.lock().unwrap().clone() else {
            let _ = out.send(Out::Snapshot(Err(
                "Docker isn't installed: set its path in Settings".into(),
            )));
            waker.wake();
            continue;
        };
        // Refreshes waiting behind this one are one refresh.
        let mut refresh = false;
        let mut jobs = vec![job];
        while let Ok(j) = rx.try_recv() {
            jobs.push(j);
        }
        for job in jobs {
            match job {
                Job::Refresh => refresh = true,
                Job::Run { args, what } => {
                    let a: Vec<&str> = args.iter().map(String::as_str).collect();
                    if let Err(e) = d.run(&a) {
                        let _ = out.send(Out::Failed(format!("Can't {what}: {}", first_line(&e))));
                    }
                    refresh = true;
                }
                Job::Inspect { key, args } => {
                    let a: Vec<&str> = args.iter().map(String::as_str).collect();
                    let i = match d.run(&a) {
                        Ok(text) => cli::parse_inspect(&text),
                        Err(e) => Inspected {
                            json: e,
                            ..Default::default()
                        },
                    };
                    let _ = out.send(Out::Inspected(key, i));
                }
            }
        }
        if refresh {
            let _ = out.send(Out::Snapshot(d.snapshot()));
        }
        waker.wake();
    }
}

/// Follow `docker events`: each one asks for a refresh. While the daemon
/// is away, try again every few seconds (listing too, to show it's back).
fn events(docker: Arc<Mutex<Option<Docker>>>, jobs: Sender<Job>, stop: Arc<AtomicBool>) {
    while !stop.load(Ordering::Relaxed) {
        let d = docker.lock().unwrap().clone();
        if let Some(d) = d {
            let _ = d.stream(&["events", "--format", "{{.Type}}"], &stop, |_, err| {
                !err && jobs.send(Job::Refresh).is_ok()
            });
        }
        // Ended: the daemon went away (or isn't there yet).
        for _ in 0..25 {
            if stop.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        if jobs.send(Job::Refresh).is_err() {
            return;
        }
    }
}

impl ServiceProvider for DockerProvider {
    fn start(&mut self, waker: Waker) {
        self.waker = Some(waker);
        self.start_threads();
    }

    fn settings_changed(&mut self, settings: &Settings) {
        let docker = cli::find(&settings.text("docker.path")).map(|program| Docker {
            program,
            context: settings.text("docker.context").trim().to_string(),
        });
        let mut d = self.docker.lock().unwrap();
        if *d != docker {
            *d = docker;
            drop(d);
            if self.waker.is_some() {
                self.snapshot = None;
                self.changed = true;
                self.start_threads();
            }
        }
    }

    fn nodes(&mut self) -> Option<Vec<ServiceNode>> {
        std::mem::take(&mut self.changed).then(|| self.tree())
    }

    fn actions(&self, key: &str) -> Vec<ServiceAction> {
        use oxide_ui::icons;
        let mut a = Vec::new();
        if key == "docker" {
            a.push(
                ServiceAction::new("refresh", "Refresh")
                    .icon(icons::refresh())
                    .toolbar(),
            );
            a.push(
                ServiceAction::new("settings", "Docker Settings…")
                    .icon(icons::general_settings())
                    .separator(),
            );
        } else if let Some(id) = key.strip_prefix("c/") {
            let c = self.container(id);
            let running = c.is_some_and(cli::Container::running);
            let paused = c.is_some_and(cli::Container::paused);
            a.push(
                ServiceAction::new("start", "Start")
                    .icon(icons::run_run())
                    .toolbar()
                    .enabled(!running && !paused),
            );
            a.push(
                ServiceAction::new("stop", "Stop")
                    .icon(icons::run_stop())
                    .toolbar()
                    .enabled(running || paused),
            );
            a.push(
                ServiceAction::new("restart", "Restart")
                    .icon(icons::run_rerun())
                    .toolbar()
                    .enabled(running),
            );
            if paused {
                a.push(ServiceAction::new("unpause", "Unpause").icon(icons::run_resume()));
            } else {
                a.push(
                    ServiceAction::new("pause", "Pause")
                        .icon(icons::run_pause())
                        .enabled(running),
                );
            }
            a.push(
                ServiceAction::new("terminal", "Create Terminal")
                    .icon(icons::tool_window_terminal())
                    .toolbar()
                    .enabled(running)
                    .separator(),
            );
            a.push(
                ServiceAction::new("delete", "Delete…")
                    .icon(icons::general_delete())
                    .toolbar()
                    .separator(),
            );
            a.push(
                ServiceAction::new("copy", "Copy Container ID")
                    .icon(icons::general_copy())
                    .separator(),
            );
        } else if key.starts_with("i/") {
            a.push(
                ServiceAction::new("delete", "Delete…")
                    .icon(icons::general_delete())
                    .toolbar(),
            );
            a.push(
                ServiceAction::new("copy", "Copy Image ID")
                    .icon(icons::general_copy())
                    .separator(),
            );
        } else if let Some(id) = key.strip_prefix("n/") {
            let builtin = self
                .snap()
                .and_then(|s| s.networks.iter().find(|n| n.id == id))
                .is_some_and(cli::Network::builtin);
            a.push(
                ServiceAction::new("delete", "Delete…")
                    .icon(icons::general_delete())
                    .toolbar()
                    .enabled(!builtin),
            );
            a.push(
                ServiceAction::new("copy", "Copy Network ID")
                    .icon(icons::general_copy())
                    .separator(),
            );
        } else if key.starts_with("v/") {
            a.push(
                ServiceAction::new("delete", "Delete…")
                    .icon(icons::general_delete())
                    .toolbar(),
            );
            a.push(
                ServiceAction::new("copy", "Copy Volume Name")
                    .icon(icons::general_copy())
                    .separator(),
            );
        } else if key.starts_with("docker/") {
            a.push(
                ServiceAction::new("refresh", "Refresh")
                    .icon(icons::refresh())
                    .toolbar(),
            );
        }
        a
    }

    fn perform(&mut self, tree: &mut WidgetTree, key: &str, action: &str) {
        match action {
            "refresh" => self.send(Job::Refresh),
            "settings" => self.requests.push(ServiceRequest::Settings(PAGE.into())),
            _ => {}
        }
        if let Some(id) = key.strip_prefix("c/") {
            let name = self
                .container(id)
                .map_or(id.to_string(), |c| c.name.clone());
            let running = self.container(id).is_some_and(cli::Container::running);
            match action {
                "start" => self.run(&["start", id], &format!("start {name}")),
                "stop" => self.run(&["stop", id], &format!("stop {name}")),
                "restart" => self.run(&["restart", id], &format!("restart {name}")),
                "pause" => self.run(&["pause", id], &format!("pause {name}")),
                "unpause" => self.run(&["unpause", id], &format!("unpause {name}")),
                "copy" => self.requests.push(ServiceRequest::Copy(id.to_string())),
                "terminal" => {
                    if let Some(d) = self.docker.lock().unwrap().clone() {
                        let mut argv = vec![d.program.display().to_string()];
                        if !d.context.is_empty() {
                            argv.extend(["--context".to_string(), d.context.clone()]);
                        }
                        // The container's shell: bash if it has one.
                        argv.extend(
                            [
                                "exec",
                                "-it",
                                id,
                                "sh",
                                "-c",
                                "command -v bash >/dev/null && exec bash || exec sh",
                            ]
                            .map(str::to_string),
                        );
                        self.requests.push(ServiceRequest::Terminal {
                            title: name.clone(),
                            argv,
                        });
                    }
                }
                "delete" => {
                    let message = if running {
                        format!(
                            "Delete container '{name}'? It's running: it will be stopped first."
                        )
                    } else {
                        format!("Delete container '{name}'?")
                    };
                    let mut args = vec!["rm"];
                    if running {
                        args.push("-f");
                    }
                    args.push(id);
                    self.ask(
                        tree,
                        "Delete Container",
                        &message,
                        args,
                        &format!("delete {name}"),
                    );
                }
                _ => {}
            }
        } else if let Some(id) = image_id(key) {
            let label = key.splitn(3, '/').nth(2).unwrap_or(id).to_string();
            let reference = self
                .snap()
                .and_then(|s| s.images.iter().find(|i| i.id == id && i.label() == label))
                .map_or(id.to_string(), cli::Image::reference);
            match action {
                "copy" => self.requests.push(ServiceRequest::Copy(id.to_string())),
                "delete" => self.ask(
                    tree,
                    "Delete Image",
                    &format!("Delete image '{label}'?"),
                    vec!["rmi", &reference],
                    &format!("delete {label}"),
                ),
                _ => {}
            }
        } else if let Some(id) = key.strip_prefix("n/") {
            let name = self
                .snap()
                .and_then(|s| s.networks.iter().find(|n| n.id == id))
                .map_or(id.to_string(), |n| n.name.clone());
            match action {
                "copy" => self.requests.push(ServiceRequest::Copy(id.to_string())),
                "delete" => self.ask(
                    tree,
                    "Delete Network",
                    &format!("Delete network '{name}'?"),
                    vec!["network", "rm", id],
                    &format!("delete {name}"),
                ),
                _ => {}
            }
        } else if let Some(name) = key.strip_prefix("v/") {
            match action {
                "copy" => self.requests.push(ServiceRequest::Copy(name.to_string())),
                "delete" => self.ask(
                    tree,
                    "Delete Volume",
                    &format!("Delete volume '{name}'? Its data will be lost."),
                    vec!["volume", "rm", name],
                    &format!("delete {name}"),
                ),
                _ => {}
            }
        }
    }

    fn details(&mut self, key: &str) -> Vec<ServiceTab> {
        self.selected = Some(key.to_string());
        let mut tabs = Vec::new();
        let table = |title: &str, columns: &[&str], rows: Vec<Vec<String>>| ServiceTab::Table {
            title: title.into(),
            columns: columns.iter().map(|c| c.to_string()).collect(),
            rows,
        };
        if key == "docker" {
            let text = match &self.snapshot {
                None => "Connecting to Docker…".to_string(),
                Some(Err(e)) => format!("Can't connect to Docker:\n\n{e}"),
                Some(Ok(s)) => format!(
                    "Connected to Docker {} (context {}).\n\n{} containers, {} running\n{} images\n{} networks\n{} volumes",
                    s.version,
                    if s.context.is_empty() {
                        "default"
                    } else {
                        &s.context
                    },
                    s.containers.len(),
                    s.containers.iter().filter(|c| c.running()).count(),
                    s.images.len(),
                    s.networks.len(),
                    s.volumes.len()
                ),
            };
            return vec![ServiceTab::Text {
                title: "Connection".into(),
                text,
            }];
        }
        let inspect = |kind: &str, id: &str| Job::Inspect {
            key: key.to_string(),
            args: vec![kind.to_string(), "inspect".into(), id.to_string()],
        };
        let job = if let Some(id) = key.strip_prefix("c/") {
            self.follow(id);
            if let Some(l) = &self.log {
                tabs.push(ServiceTab::Log {
                    title: "Log".into(),
                    doc: l.doc.clone(),
                });
            }
            Some(inspect("container", id))
        } else if let Some(id) = image_id(key) {
            Some(inspect("image", id))
        } else if let Some(id) = key.strip_prefix("n/") {
            Some(inspect("network", id))
        } else {
            key.strip_prefix("v/").map(|name| inspect("volume", name))
        };
        match self.inspected.get(key) {
            Some(i) => {
                if key.starts_with("c/") {
                    tabs.push(table(
                        "Environment Variables",
                        &["Name", "Value"],
                        i.env.clone(),
                    ));
                    tabs.push(table(
                        "Port Bindings",
                        &["Container Port", "Host"],
                        i.ports.clone(),
                    ));
                    tabs.push(table(
                        "Volume Bindings",
                        &["Source", "Destination", "Type", "Mode"],
                        i.mounts.clone(),
                    ));
                }
                if !i.labels.is_empty() || key.starts_with("c/") || key.starts_with("i/") {
                    tabs.push(table("Labels", &["Name", "Value"], i.labels.clone()));
                }
                tabs.push(ServiceTab::Text {
                    title: "Inspection".into(),
                    text: i.json.clone(),
                });
            }
            None => {
                tabs.push(ServiceTab::Text {
                    title: "Inspection".into(),
                    text: "Loading…".into(),
                });
                if let Some(j) = job {
                    self.send(j);
                }
            }
        }
        tabs
    }

    fn details_changed(&mut self) -> bool {
        std::mem::take(&mut self.details_dirty)
    }

    fn poll(&mut self, tree: &mut WidgetTree) {
        while let Ok(out) = self.out.try_recv() {
            match out {
                Out::Snapshot(s) => {
                    let before = self.snapshot.take();
                    // A container's state changed: its details read again.
                    if let (Some(Ok(old)), Ok(new)) = (&before, &s) {
                        for c in &new.containers {
                            let same = old
                                .containers
                                .iter()
                                .any(|o| o.id == c.id && o.status == c.status);
                            if !same {
                                self.inspected.remove(&format!("c/{}", c.id));
                                if self.selected.as_deref() == Some(&format!("c/{}", c.id)) {
                                    self.details_dirty = true;
                                }
                            }
                        }
                    }
                    if self.selected.as_deref() == Some("docker") {
                        self.details_dirty = true;
                    }
                    self.changed |= before.as_ref() != Some(&s);
                    self.snapshot = Some(s);
                }
                Out::Failed(e) => self.requests.push(ServiceRequest::Notice(e)),
                Out::Inspected(key, i) => {
                    if self.selected.as_ref() == Some(&key) {
                        self.details_dirty = true;
                    }
                    self.inspected.insert(key, i);
                }
                Out::Log(id, line, err) => {
                    if let Some(l) = &self.log
                        && l.id == id
                    {
                        let mut doc = l.doc.borrow_mut();
                        doc.write(&line, if err { Kind::Err } else { Kind::Out });
                        doc.write("\n", if err { Kind::Err } else { Kind::Out });
                    }
                }
            }
        }
        // A deletion confirmed.
        if let Some(c) = self.confirm.take() {
            match c.choice.get() {
                Some(0) => {
                    tree.close_overlay(c.dialog);
                    let args: Vec<&str> = c.args.iter().map(String::as_str).collect();
                    self.run(&args, &c.what);
                }
                Some(_) => tree.close_overlay(c.dialog),
                None if tree.is_overlay(c.dialog) => self.confirm = Some(c),
                None => {}
            }
        }
    }

    fn take_requests(&mut self) -> Vec<ServiceRequest> {
        std::mem::take(&mut self.requests)
    }

    fn stop(&mut self) {
        self.stop_events.store(true, Ordering::Relaxed);
        if let Some(l) = self.log.take() {
            l.stop.store(true, Ordering::Relaxed);
        }
        self.jobs = None;
    }
}

impl Drop for DockerProvider {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Snapshot {
        Snapshot {
            version: "29.8.2".into(),
            context: "orbstack".into(),
            containers: cli::parse_containers(
                r#"{"ID":"c1","Image":"alpine","Labels":"","Names":"web","State":"running","Status":"Up 3 hours"}
{"ID":"c2","Image":"alpine","Labels":"","Names":"job","State":"exited","Status":"Exited (0) 2 days ago"}"#,
            ),
            images: cli::parse_images(
                r#"{"Containers":"2","CreatedSince":"1 day ago","ID":"sha256:aaaa","Repository":"alpine","Size":"8MB","Tag":"3"}"#,
            ),
            networks: cli::parse_networks(
                r#"{"Driver":"bridge","ID":"n1","Labels":"","Name":"bridge"}"#,
            ),
            volumes: cli::parse_volumes(r#"{"Driver":"local","Labels":"","Name":"data"}"#),
        }
    }

    #[test]
    fn the_tree_and_its_actions() {
        let mut p = DockerProvider::new();
        assert_eq!(p.nodes().unwrap()[0].detail.as_deref(), Some("Connecting…"));
        p.snapshot = Some(Ok(snapshot()));
        p.changed = true;
        let root = &p.nodes().unwrap()[0];
        assert_eq!(root.detail.as_deref(), Some("orbstack · Docker 29.8.2"));
        let groups: Vec<(&str, Option<&str>)> = root
            .children
            .iter()
            .map(|g| (g.label.as_str(), g.detail.as_deref()))
            .collect();
        assert_eq!(
            groups,
            [
                ("Containers", Some("2 · 1 running")),
                ("Images", Some("1")),
                ("Networks", Some("1")),
                ("Volumes", Some("1"))
            ]
        );
        let containers: Vec<&str> = root.children[0]
            .children
            .iter()
            .map(|c| c.label.as_str())
            .collect();
        assert_eq!(containers, ["job", "web"]);
        assert_eq!(root.children[1].children[0].label, "alpine:3");
        // What's offered follows the state.
        let on = |key: &str, id: &str| {
            p.actions(key)
                .into_iter()
                .find(|a| a.id == id)
                .map(|a| a.enabled)
        };
        assert_eq!(on("c/c1", "start"), Some(false));
        assert_eq!(on("c/c1", "stop"), Some(true));
        assert_eq!(on("c/c1", "terminal"), Some(true));
        assert_eq!(on("c/c2", "start"), Some(true));
        assert_eq!(on("c/c2", "terminal"), Some(false));
        assert_eq!(on("n/n1", "delete"), Some(false), "Docker's own network");
        assert_eq!(on("v/data", "delete"), Some(true));
        // A daemon away: why, in red.
        p.snapshot = Some(Err("Cannot connect to the Docker daemon\nmore".into()));
        p.changed = true;
        let root = &p.nodes().unwrap()[0];
        assert_eq!(
            root.detail.as_deref(),
            Some("Cannot connect to the Docker daemon")
        );
        assert!(root.children.is_empty());
    }
}
