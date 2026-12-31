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
use oxide_ui::kit::widgets::{Dialog, Label, TextField, Toggle};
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
    compose: Icon,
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
            compose: icon(include_bytes!("../../../icons/compose.svg")),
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
    /// A running container's folder (`ls -la`).
    Files {
        id: String,
        path: String,
    },
    /// A running container's processes (`docker top`).
    Top {
        id: String,
    },
    /// An image's layers (`docker history`).
    History {
        id: String,
    },
    /// A container's file copied out, to open (`docker cp`).
    CopyOut {
        id: String,
        path: String,
    },
}

/// What comes back.
enum Out {
    Snapshot(Result<Snapshot, String>),
    /// A line for the status bar: what failed, or what was done.
    Notice(String),
    Inspected(String, Inspected),
    /// A line of a container's log (its id; standard error?).
    Log(String, String, bool),
    Files(String, String, Result<Vec<cli::Entry>, String>),
    Top(String, Result<Table, String>),
    History(String, Result<Table, String>),
    Copied(Result<std::path::PathBuf, String>),
    /// A pull's output, and its end.
    PullLine(String, bool),
    PullDone(String, Result<(), String>),
    /// Registries with Docker's credentials.
    LoggedIn(Vec<String>),
    Repos(String, Result<Vec<String>, String>),
    Tags(String, String, Result<Vec<String>, String>),
}

/// A table's columns and rows.
type Table = (Vec<String>, Vec<Vec<String>>);

/// A dialog's fields being filled in: Pull Image… or Create Container….
struct Form {
    dialog: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    kind: FormKind,
    values: Vec<Rc<RefCell<String>>>,
    remove: Rc<Cell<bool>>,
}

enum FormKind {
    Pull,
    /// Create Container… from this image.
    Create(String),
    /// Push… this image (its reference).
    Push(String),
    /// Log In… to this registry.
    Login(String),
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
    form: Option<Form>,
    stop_events: Arc<AtomicBool>,
    /// Each container's Files folder, and what's in it.
    paths: HashMap<String, String>,
    files: HashMap<String, Result<Vec<cli::Entry>, String>>,
    tops: HashMap<String, Result<Table, String>>,
    histories: HashMap<String, Result<Table, String>>,
    /// Pulls' output (the Images node's Pull tab).
    pull_log: Rc<RefCell<ConsoleDoc>>,
    pulled: bool,
    /// Registries: the settings', and those Docker has credentials for.
    listed: Vec<String>,
    logged: Vec<String>,
    repos: HashMap<String, Result<Vec<String>, String>>,
    tags: HashMap<(String, String), Result<Vec<String>, String>>,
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
            form: None,
            paths: HashMap::new(),
            files: HashMap::new(),
            tops: HashMap::new(),
            histories: HashMap::new(),
            pull_log: Rc::default(),
            pulled: false,
            listed: Vec::new(),
            logged: Vec::new(),
            repos: HashMap::new(),
            tags: HashMap::new(),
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
        let args: Vec<String> = match id.strip_prefix("p/") {
            // A Compose project: all its services' logs, each line led by
            // its service.
            Some(project) => {
                let mut a = self.compose_args(project);
                a.extend(["logs", "-f", "--tail", "500"].map(str::to_string));
                a
            }
            None => ["logs", "-f", "--tail", "2000", id]
                .map(str::to_string)
                .to_vec(),
        };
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
                let a: Vec<&str> = args.iter().map(String::as_str).collect();
                let _ = docker.stream(&a, &s, |line, err| {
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

    /// `docker pull image`, its output in the Images node's Pull tab.
    fn pull(&mut self, image: &str) {
        self.transfer(
            Vec::new(),
            vec!["pull".into(), image.into()],
            format!("Pulled {image}"),
            format!("pull {image}"),
        );
    }

    /// `docker <first…>` in turn, then `docker <last>` followed into the
    /// Images node's Pull and Push tab; `done` said when it worked, `what`
    /// when it didn't.
    fn transfer(&mut self, first: Vec<Vec<String>>, last: Vec<String>, done: String, what: String) {
        let Some(docker) = self.docker.lock().unwrap().clone() else {
            return;
        };
        self.pulled = true;
        {
            let mut log = self.pull_log.borrow_mut();
            for c in first.iter().chain([&last]) {
                log.write(&format!("docker {}\n", c.join(" ")), Kind::Command);
            }
        }
        if self.selected.as_deref() == Some("docker/images") {
            self.details_dirty = true;
        }
        let (out, waker) = (self.out_tx.clone(), self.waker.clone());
        let stop = self.stop_events.clone();
        std::thread::Builder::new()
            .name("docker-pull".into())
            .spawn(move || {
                for c in &first {
                    let a: Vec<&str> = c.iter().map(String::as_str).collect();
                    if let Err(e) = docker.run(&a) {
                        let _ = out.send(Out::PullDone(what, Err(e)));
                        if let Some(w) = &waker {
                            w.wake();
                        }
                        return;
                    }
                }
                let mut failed = None;
                let a: Vec<&str> = last.iter().map(String::as_str).collect();
                let r = docker.stream(&a, &stop, |line, err| {
                    if err {
                        failed = Some(line.clone());
                    }
                    let _ = out.send(Out::PullLine(line, err));
                    if let Some(w) = &waker {
                        w.wake();
                    }
                    true
                });
                let result = match (r, failed) {
                    (Err(e), _) | (Ok(()), Some(e)) => Err(e),
                    (Ok(()), None) => Ok(()),
                };
                let _ = out.send(Out::PullDone(
                    if result.is_ok() { done } else { what },
                    result,
                ));
                if let Some(w) = &waker {
                    w.wake();
                }
            })
            .expect("spawn docker pull");
    }

    /// The registries shown: the settings', then those Docker has
    /// credentials for.
    fn registries(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for r in self.listed.iter().chain(&self.logged) {
            let n = super::registry::normalize(r);
            if !n.is_empty() && !out.contains(&n) {
                out.push(n);
            }
        }
        out
    }

    fn registry_nodes(&self) -> Vec<ServiceNode> {
        self.registries()
            .into_iter()
            .map(|r| {
                let logged = self.logged.contains(&r);
                let repos = match self.repos.get(&r) {
                    Some(Ok(names)) => names
                        .iter()
                        .map(|repo| {
                            let tags = match self.tags.get(&(r.clone(), repo.clone())) {
                                Some(Ok(t)) => t
                                    .iter()
                                    .map(|t| ServiceNode {
                                        key: format!("rt/{r}/{repo}:{t}"),
                                        label: t.clone(),
                                        icon: Some(self.icons.image.clone()),
                                        ..Default::default()
                                    })
                                    .collect(),
                                _ => Vec::new(),
                            };
                            ServiceNode {
                                key: format!("rr/{r}/{repo}"),
                                label: repo.clone(),
                                detail: match self.tags.get(&(r.clone(), repo.clone())) {
                                    Some(Ok(t)) => Some(format!(
                                        "{} tag{}",
                                        t.len(),
                                        if t.len() == 1 { "" } else { "s" }
                                    )),
                                    Some(Err(e)) => Some(e.clone()),
                                    None => None,
                                },
                                icon: Some(self.icons.image.clone()),
                                children: tags,
                                ..Default::default()
                            }
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                ServiceNode {
                    key: format!("r/{r}"),
                    label: if r == "docker.io" {
                        "Docker Hub".into()
                    } else {
                        r.clone()
                    },
                    detail: Some(match self.repos.get(&r) {
                        Some(Err(e)) => e.clone(),
                        _ if logged => "logged in".into(),
                        _ => "not logged in".into(),
                    }),
                    detail_color: logged.then(|| theme::SUCCESS.into()),
                    icon: Some(self.icons.docker.clone()),
                    children: repos,
                }
            })
            .collect()
    }

    /// A registry's repositories, or a repository's tags, read off the UI
    /// thread.
    fn list_registry(&mut self, server: &str, repo: Option<&str>) {
        let (out, waker) = (self.out_tx.clone(), self.waker.clone());
        let (server, repo) = (server.to_string(), repo.map(str::to_string));
        std::thread::Builder::new()
            .name("docker-registry".into())
            .spawn(move || {
                let creds = super::registry::credentials(&server);
                let said = match repo {
                    Some(repo) => {
                        let r = super::registry::tags(&server, &repo, creds.as_ref());
                        Out::Tags(server, repo, r)
                    }
                    None => {
                        let r = super::registry::repositories(&server, creds.as_ref());
                        Out::Repos(server, r)
                    }
                };
                let _ = out.send(said);
                if let Some(w) = waker {
                    w.wake();
                }
            })
            .expect("spawn docker registry");
    }

    /// Push…: where to (a registry's repository and tag).
    fn push_form(&mut self, tree: &mut WidgetTree, image: &str) {
        let value: Rc<RefCell<String>> = Rc::new(RefCell::new(image.to_string()));
        let v = value.clone();
        let start = image.to_string();
        let (dialog, choice) = Dialog::show_with(
            tree,
            "Push Image",
            &[&format!(
                "Push {image} to a registry: give it the registry's name, its repository and a tag (ghcr.io/owner/app:1.0). Log in to the registry first."
            )],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let id = field(tree, body, "Push as", "registry/repository:tag", &v, true);
                if let Some(f) = tree.get_mut::<TextField>(id) {
                    f.set_text(start.clone());
                }
            })),
            &["Push", "Cancel"],
            0,
            1,
        );
        self.form = Some(Form {
            dialog,
            choice,
            kind: FormKind::Push(image.to_string()),
            values: vec![value],
            remove: Rc::default(),
        });
    }

    /// Log In…: a user and a password or token, given to `docker login`.
    fn login_form(&mut self, tree: &mut WidgetTree, server: &str) {
        let values: Vec<Rc<RefCell<String>>> = (0..2).map(|_| Rc::default()).collect();
        let vs = values.clone();
        let name = if server == "docker.io" {
            "Docker Hub".to_string()
        } else {
            server.to_string()
        };
        let (dialog, choice) = Dialog::show_with(
            tree,
            "Log In to Registry",
            &[&format!(
                "Log in to {name}. Docker keeps the credentials (its credential store), as `docker login` does."
            )],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                field(tree, body, "User name", "", &vs[0], true);
                tree.add_child(
                    body,
                    Label::new("Password or access token").color(theme::UI_TEXT_SECONDARY),
                );
                let v = vs[1].clone();
                tree.add_child(
                    body,
                    TextField::new("")
                        .secure()
                        .width(420.0)
                        .on_change(move |_, text| *v.borrow_mut() = text.to_string()),
                );
            })),
            &["Log In", "Cancel"],
            0,
            1,
        );
        self.form = Some(Form {
            dialog,
            choice,
            kind: FormKind::Login(server.to_string()),
            values,
            remove: Rc::default(),
        });
    }

    /// Pull Image…: the image's name asked for.
    fn pull_form(&mut self, tree: &mut WidgetTree) {
        let value: Rc<RefCell<String>> = Rc::default();
        let v = value.clone();
        let (dialog, choice) = Dialog::show_with(
            tree,
            "Pull Image",
            &[
                "The image to pull, with its tag (latest if none): nginx, postgres:17, ghcr.io/owner/name:tag.",
            ],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                field(tree, body, "Image", "nginx:latest", &v, true);
            })),
            &["Pull", "Cancel"],
            0,
            1,
        );
        self.form = Some(Form {
            dialog,
            choice,
            kind: FormKind::Pull,
            values: vec![value],
            remove: Rc::default(),
        });
    }

    /// Create Container…: what `docker run` takes, for `image`.
    fn create_form(&mut self, tree: &mut WidgetTree, image: &str) {
        let values: Vec<Rc<RefCell<String>>> = (0..5).map(|_| Rc::default()).collect();
        let remove: Rc<Cell<bool>> = Rc::default();
        let (vs, r) = (values.clone(), remove.clone());
        let (dialog, choice) = Dialog::show_with(
            tree,
            "Create Container",
            &[&format!("A container from {image}, started at once.")],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                field(
                    tree,
                    body,
                    "Name",
                    "Docker picks one if empty",
                    &vs[0],
                    true,
                );
                field(
                    tree,
                    body,
                    "Ports",
                    "8080:80, 127.0.0.1:5432:5432",
                    &vs[1],
                    false,
                );
                field(
                    tree,
                    body,
                    "Environment variables",
                    "KEY=value, OTHER=value",
                    &vs[2],
                    false,
                );
                field(
                    tree,
                    body,
                    "Volume bindings",
                    "/host/path:/container/path[:ro]",
                    &vs[3],
                    false,
                );
                field(
                    tree,
                    body,
                    "Command",
                    "The image's own if empty",
                    &vs[4],
                    false,
                );
                tree.add_child(
                    body,
                    Toggle::new("Delete the container when it stops", false)
                        .on_change(move |_, on| r.set(on)),
                );
            })),
            &["Run", "Cancel"],
            0,
            1,
        );
        self.form = Some(Form {
            dialog,
            choice,
            kind: FormKind::Create(image.to_string()),
            values,
            remove,
        });
    }

    /// A Compose project's containers.
    fn project(&self, name: &str) -> Vec<&cli::Container> {
        self.snap()
            .map(|s| {
                s.containers
                    .iter()
                    .filter(|c| c.compose().is_some_and(|(p, _)| p == name))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// `compose -p <project>`, with its files and folder (from its
    /// containers' labels) when they're still there.
    fn compose_args(&self, project: &str) -> Vec<String> {
        let mut a: Vec<String> = vec!["compose".into(), "-p".into(), project.into()];
        let first = self.project(project).first().map(|c| (*c).clone());
        if let Some(c) = first {
            let files: Vec<&str> = c
                .label("com.docker.compose.project.config_files")
                .map(|f| {
                    f.split(',')
                        .filter(|f| std::path::Path::new(f).is_file())
                        .collect()
                })
                .unwrap_or_default();
            for f in files {
                a.extend(["-f".into(), f.to_string()]);
            }
            if let Some(dir) = c
                .label("com.docker.compose.project.working_dir")
                .filter(|d| std::path::Path::new(d).is_dir())
            {
                a.extend(["--project-directory".into(), dir.to_string()]);
            }
        }
        a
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
        self.ask_with(tree, title, message, args, what, "Delete");
    }

    /// A question whose yes is `button`, then `docker <args>`.
    fn ask_with(
        &mut self,
        tree: &mut WidgetTree,
        title: &str,
        message: &str,
        args: Vec<&str>,
        what: &str,
        button: &str,
    ) {
        let (dialog, choice) =
            Dialog::show_with(tree, title, &[message], None, &[button, "Cancel"], 0, 1);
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
                // Short, so the row keeps its name; why in its details.
                root.detail = Some(why(e).short.to_string());
                root.detail_color = Some(theme::ERROR.into());
            }
            Some(Ok(s)) => {
                root.detail = Some(if s.context.is_empty() {
                    format!("Docker {}", s.version)
                } else {
                    format!("{} · Docker {}", s.context, s.version)
                });
                let node_of = |c: &cli::Container| ServiceNode {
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
                };
                // Compose projects' containers under their project, by
                // name; the others after.
                let mut projects: std::collections::BTreeMap<&str, Vec<&cli::Container>> =
                    Default::default();
                let mut loose = Vec::new();
                for c in &s.containers {
                    match c.compose() {
                        Some((p, _)) => projects.entry(p).or_default().push(c),
                        None => loose.push(c),
                    }
                }
                let mut containers: Vec<ServiceNode> = projects
                    .into_iter()
                    .map(|(p, cs)| {
                        let up = cs.iter().filter(|c| c.running()).count();
                        ServiceNode {
                            key: format!("p/{p}"),
                            label: p.to_string(),
                            detail: Some(if up > 0 {
                                format!("{} · {up} running", cs.len())
                            } else {
                                cs.len().to_string()
                            }),
                            detail_color: (up > 0).then(|| theme::SUCCESS.into()),
                            icon: Some(self.icons.compose.clone()),
                            children: cs.into_iter().map(node_of).collect(),
                        }
                    })
                    .collect();
                containers.extend(loose.into_iter().map(node_of));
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
                    group(
                        "docker/registries",
                        "Registries",
                        self.registries().len().to_string(),
                        self.registry_nodes(),
                    ),
                ];
            }
        }
        vec![root]
    }
}

/// A labelled text field in a dialog's body, its text kept in `value`.
fn field(
    tree: &mut WidgetTree,
    body: WidgetId,
    label: &str,
    placeholder: &str,
    value: &Rc<RefCell<String>>,
    focus: bool,
) -> WidgetId {
    tree.add_child(
        body,
        Label::new(label)
            .color(theme::UI_TEXT_SECONDARY)
            .with_style(oxide_ui::kit::taffy::Style {
                margin: oxide_ui::kit::taffy::Rect {
                    top: oxide_ui::kit::taffy::LengthPercentageAuto::length(6.0),
                    ..oxide_ui::kit::taffy::Rect::zero()
                },
                ..Default::default()
            }),
    );
    let v = value.clone();
    let id = tree.add_child(
        body,
        TextField::new(placeholder)
            .width(420.0)
            .on_change(move |_, text| *v.borrow_mut() = text.to_string()),
    );
    if focus {
        tree.set_focus(Some(id));
    }
    id
}

/// Why Docker can't be reached, from its error: a word for the tree, a
/// heading and what to do, for the details.
struct Why {
    short: &'static str,
    heading: &'static str,
    hint: &'static str,
}

fn why(e: &str) -> Why {
    let l = e.to_ascii_lowercase();
    if l.contains("isn't installed") {
        Why {
            short: "Not installed",
            heading: "Docker isn't installed",
            hint: "Install Docker (Docker Desktop, OrbStack, Colima or Docker Engine), or set the path to Docker's command in Docker's settings.",
        }
    } else if l.contains("permission denied") {
        Why {
            short: "Permission denied",
            heading: "Docker refused the connection",
            hint: "Your user may not be allowed to use Docker's socket (on Linux, add it to the docker group).",
        }
    } else if l.contains("context") && (l.contains("not found") || l.contains("does not exist")) {
        Why {
            short: "No such context",
            heading: "Docker's context doesn't exist",
            hint: "Choose another context in Docker's settings.",
        }
    } else if l.contains("daemon")
        || l.contains("no such file or directory")
        || l.contains("connection refused")
    {
        Why {
            short: "Not running",
            heading: "Docker isn't running",
            hint: "Start Docker (Docker Desktop, OrbStack or Colima), or choose another context in Docker's settings.",
        }
    } else {
        Why {
            short: "Can't connect",
            heading: "Can't connect to Docker",
            hint: "Check that Docker is running and that Docker's settings use the right context.",
        }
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
                        let _ = out.send(Out::Notice(format!("Can't {what}: {}", first_line(&e))));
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
                Job::Files { id, path } => {
                    // A trailing slash: a link's folder listed, not the link.
                    let dir = format!("{}/", path.trim_end_matches('/'));
                    let r = d
                        .run(&["exec", &id, "ls", "-la", &dir])
                        .map(|t| cli::parse_ls(&t))
                        .map_err(|e| first_line(&e).to_string());
                    let _ = out.send(Out::Files(id, path, r));
                }
                Job::Top { id } => {
                    let r = d
                        .run(&["top", &id])
                        .map(|t| cli::parse_top(&t))
                        .map_err(|e| first_line(&e).to_string());
                    let _ = out.send(Out::Top(id, r));
                }
                Job::History { id } => {
                    let r = d
                        .run(&[
                            "history",
                            "--no-trunc",
                            "--format",
                            "{{.CreatedSince}}\t{{.Size}}\t{{.CreatedBy}}",
                            &id,
                        ])
                        .map(|t| {
                            let rows = t
                                .lines()
                                .map(|l| l.splitn(3, '\t').map(str::to_string).collect())
                                .collect();
                            (
                                vec!["Created".into(), "Size".into(), "Created By".into()],
                                rows,
                            )
                        })
                        .map_err(|e| first_line(&e).to_string());
                    let _ = out.send(Out::History(id, r));
                }
                Job::CopyOut { id, path } => {
                    let name = path.rsplit('/').next().unwrap_or("file").to_string();
                    let dir = std::env::temp_dir()
                        .join("oxide-docker")
                        .join(cli::short_id(&id));
                    let dest = dir.join(&name);
                    let r = std::fs::create_dir_all(&dir)
                        .map_err(|e| e.to_string())
                        .and_then(|()| {
                            let from = format!("{id}:{path}");
                            d.run(&["cp", &from, &dest.display().to_string()])
                        })
                        .map(|_| dest)
                        .map_err(|e| format!("Can't copy {path} out: {}", first_line(&e)));
                    let _ = out.send(Out::Copied(r));
                }
            }
        }
        if refresh {
            let _ = out.send(Out::Snapshot(d.snapshot()));
            let _ = out.send(Out::LoggedIn(super::registry::logged_in()));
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
        let listed = settings.list("docker.registries");
        if listed != self.listed {
            self.listed = listed;
            self.changed = true;
        }
        let docker = cli::find(&settings.text("docker.path")).map(|program| Docker {
            program,
            context: settings.text("docker.context").trim().to_string(),
        });
        // The run configurations use the same (D-898).
        crate::run::set_program(
            docker.as_ref().map(|d| d.program.clone()),
            docker.as_ref().map_or("", |d| d.context.as_str()),
        );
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
        } else if key == "docker/registries" {
            a.push(
                ServiceAction::new("refresh", "Refresh")
                    .icon(icons::refresh())
                    .toolbar(),
            );
            a.push(
                ServiceAction::new("add", "Add Registry…")
                    .icon(icons::general_add())
                    .toolbar(),
            );
        } else if let Some(r) = key.strip_prefix("r/") {
            let logged = self.logged.iter().any(|l| l == r);
            a.push(
                ServiceAction::new("refresh", "Refresh")
                    .icon(icons::refresh())
                    .toolbar(),
            );
            a.push(
                ServiceAction::new("login", "Log In…")
                    .icon(icons::general_user())
                    .toolbar(),
            );
            a.push(ServiceAction::new("logout", "Log Out").enabled(logged));
            a.push(
                ServiceAction::new("pull", "Pull Image…")
                    .icon(icons::vcs_incoming())
                    .separator(),
            );
        } else if key.starts_with("rr/") {
            a.push(
                ServiceAction::new("refresh", "Refresh")
                    .icon(icons::refresh())
                    .toolbar(),
            );
        } else if key.starts_with("rt/") {
            a.push(
                ServiceAction::new("pull", "Pull")
                    .icon(icons::vcs_incoming())
                    .toolbar()
                    .default_action(),
            );
            a.push(ServiceAction::new("copy", "Copy Reference").icon(icons::general_copy()));
        } else if let Some(p) = key.strip_prefix("p/") {
            let cs = self.project(p);
            let up = cs.iter().any(|c| c.running());
            let all_up = !cs.is_empty() && cs.iter().all(|c| c.running());
            a.push(
                ServiceAction::new("up", "Up")
                    .icon(icons::run_run())
                    .toolbar()
                    .enabled(!all_up),
            );
            a.push(
                ServiceAction::new("stop", "Stop")
                    .icon(icons::run_stop())
                    .toolbar()
                    .enabled(up),
            );
            a.push(
                ServiceAction::new("restart", "Restart")
                    .icon(icons::run_rerun())
                    .toolbar()
                    .enabled(up),
            );
            a.push(
                ServiceAction::new("down", "Down…")
                    .icon(icons::general_delete())
                    .toolbar()
                    .separator(),
            );
            let file = cs
                .first()
                .and_then(|c| c.label("com.docker.compose.project.config_files"))
                .and_then(|f| f.split(',').next())
                .is_some_and(|f| std::path::Path::new(f).is_file());
            a.push(
                ServiceAction::new("open", "Open Compose File")
                    .icon(icons::doc_edit())
                    .enabled(file)
                    .separator(),
            );
        } else if key.starts_with("i/") {
            let tagged = !key.contains("<none>");
            a.push(
                ServiceAction::new("create", "Create Container…")
                    .icon(icons::run_run())
                    .toolbar()
                    .default_action(),
            );
            a.push(
                ServiceAction::new("pull", "Pull")
                    .icon(icons::vcs_incoming())
                    .enabled(tagged),
            );
            a.push(
                ServiceAction::new("push", "Push…")
                    .icon(icons::vcs_push())
                    .toolbar()
                    .enabled(tagged),
            );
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
            let prune = match key {
                "docker/containers" => "Delete Stopped Containers…",
                "docker/images" => {
                    a.push(
                        ServiceAction::new("pull", "Pull Image…")
                            .icon(icons::vcs_incoming())
                            .toolbar(),
                    );
                    "Delete Unused Images…"
                }
                "docker/networks" => "Delete Unused Networks…",
                _ => "Delete Unused Volumes…",
            };
            a.push(
                ServiceAction::new("prune", prune)
                    .icon(icons::general_delete())
                    .separator(),
            );
        }
        a
    }

    fn perform(&mut self, tree: &mut WidgetTree, key: &str, action: &str) {
        match action {
            "refresh" => {
                // A container's processes and files read again too.
                if let Some(id) = key.strip_prefix("c/") {
                    self.tops.remove(id);
                    self.files.remove(id);
                    self.details_dirty = true;
                }
                // Not connected: connecting again, so trying shows.
                if matches!(self.snapshot, Some(Err(_))) {
                    self.snapshot = None;
                    self.changed = true;
                    self.details_dirty |= self.selected.as_deref() == Some("docker");
                }
                self.send(Job::Refresh);
            }
            "settings" => self.requests.push(ServiceRequest::Settings(PAGE.into())),
            "pull" if key == "docker/images" => self.pull_form(tree),
            "prune" => {
                let (title, message, args): (&str, &str, Vec<&str>) = match key {
                    "docker/containers" => (
                        "Delete Stopped Containers",
                        "Delete every stopped container?",
                        vec!["container", "prune", "-f"],
                    ),
                    "docker/images" => (
                        "Delete Unused Images",
                        "Delete the images no tag and no container uses (dangling ones)?",
                        vec!["image", "prune", "-f"],
                    ),
                    "docker/networks" => (
                        "Delete Unused Networks",
                        "Delete the networks no container uses?",
                        vec!["network", "prune", "-f"],
                    ),
                    _ => (
                        "Delete Unused Volumes",
                        "Delete the anonymous volumes no container uses? Their data will be lost.",
                        vec!["volume", "prune", "-f"],
                    ),
                };
                self.ask(tree, title, message, args, &title.to_lowercase());
            }
            _ => {}
        }
        if key == "docker/registries" && action == "add" {
            self.requests.push(ServiceRequest::Settings(PAGE.into()));
            return;
        }
        if let Some(r) = key.strip_prefix("r/") {
            let r = r.to_string();
            match action {
                "refresh" => {
                    self.repos.remove(&r);
                    self.tags.retain(|(s, _), _| *s != r);
                    self.list_registry(&r, None);
                    self.changed = true;
                }
                "login" => self.login_form(tree, &r),
                "logout" => self.run(&["logout", &r], &format!("log out of {r}")),
                "pull" => self.pull_form(tree),
                _ => {}
            }
            return;
        }
        if let Some(rest) = key.strip_prefix("rr/") {
            if action == "refresh"
                && let Some((server, repo)) = rest.split_once('/')
            {
                self.tags.remove(&(server.to_string(), repo.to_string()));
                self.list_registry(server, Some(repo));
            }
            return;
        }
        if let Some(rest) = key.strip_prefix("rt/") {
            if let Some((server, repo_tag)) = rest.split_once('/')
                && let Some((repo, tag)) = repo_tag.rsplit_once(':')
            {
                let reference = super::registry::reference(server, repo, tag);
                match action {
                    "pull" => self.pull(&reference),
                    "copy" => self.requests.push(ServiceRequest::Copy(reference)),
                    _ => {}
                }
            }
            return;
        }
        if let Some(p) = key.strip_prefix("p/") {
            let mut args = self.compose_args(p);
            match action {
                "up" => {
                    args.extend(["up".into(), "-d".into()]);
                    let a: Vec<&str> = args.iter().map(String::as_str).collect();
                    self.run(&a, &format!("start {p}"));
                }
                "stop" | "restart" => {
                    args.push(action.to_string());
                    let a: Vec<&str> = args.iter().map(String::as_str).collect();
                    self.run(&a, &format!("{action} {p}"));
                }
                "down" => {
                    args.push("down".into());
                    let a: Vec<&str> = args.iter().map(String::as_str).collect();
                    self.ask_with(
                        tree,
                        "Compose Down",
                        &format!("Stop and delete project '{p}''s containers and networks? Its volumes are kept."),
                        a,
                        &format!("take {p} down"),
                        "Down",
                    );
                }
                "open" => {
                    let file = self
                        .project(p)
                        .first()
                        .and_then(|c| c.label("com.docker.compose.project.config_files"))
                        .and_then(|f| f.split(',').next())
                        .map(std::path::PathBuf::from);
                    if let Some(f) = file {
                        self.requests.push(ServiceRequest::Open(f));
                    }
                }
                _ => {}
            }
            return;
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
                "create" => self.create_form(tree, &reference),
                "push" => self.push_form(tree, &reference),
                "pull" => self.pull(&reference),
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
        let table = |title: &str, columns: &[&str], rows: Vec<Vec<String>>| ServiceTab::Table {
            title: title.into(),
            columns: columns.iter().map(|c| c.to_string()).collect(),
            rows,
        };
        let text = |title: &str, text: &str| ServiceTab::Text {
            title: title.into(),
            text: text.into(),
        };
        if key == "docker" {
            let message = |heading: &str, text: &str, buttons: &[(&str, &str)], detail: &str| {
                vec![ServiceTab::Message {
                    title: "Connection".into(),
                    heading: heading.into(),
                    text: text.into(),
                    detail: detail.into(),
                    buttons: buttons
                        .iter()
                        .map(|(id, t)| (id.to_string(), t.to_string()))
                        .collect(),
                }]
            };
            let body = match &self.snapshot {
                None => return message("Connecting to Docker…", "", &[], ""),
                Some(Err(e)) => {
                    let w = why(e);
                    return message(
                        w.heading,
                        &format!(
                            "{}\n\nOxIDE keeps trying, and this fills in once Docker is up.",
                            w.hint
                        ),
                        &[("refresh", "Try Again"), ("settings", "Docker Settings…")],
                        e,
                    );
                }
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
            return vec![text("Connection", &body)];
        }
        // The Images node: the pulls' output, once there's been one.
        if key == "docker/images" {
            return if self.pulled {
                vec![ServiceTab::Log {
                    title: "Pull and Push".into(),
                    doc: self.pull_log.clone(),
                }]
            } else {
                Vec::new()
            };
        }
        // A registry: its repositories read when it's chosen; a
        // repository: its tags.
        if let Some(r) = key.strip_prefix("r/") {
            let r = r.to_string();
            let logged = self.logged.contains(&r);
            let body = match self.repos.get(&r) {
                Some(Ok(names)) => format!(
                    "{r}: {}\n\n{} repositories:\n    {}",
                    if logged { "logged in" } else { "not logged in" },
                    names.len(),
                    names.join("\n    ")
                ),
                Some(Err(e)) => format!("{r}: can't list its repositories: {e}"),
                None => {
                    self.list_registry(&r, None);
                    format!("{r}: listing its repositories…")
                }
            };
            return vec![text("Registry", &body)];
        }
        if let Some(rest) = key.strip_prefix("rr/") {
            let Some((server, repo)) = rest.split_once('/') else {
                return Vec::new();
            };
            let k = (server.to_string(), repo.to_string());
            let body = match self.tags.get(&k) {
                Some(Ok(t)) => format!("{repo}: {} tags\n\n    {}", t.len(), t.join("\n    ")),
                Some(Err(e)) => format!("Can't list {repo}'s tags: {e}"),
                None => {
                    self.list_registry(server, Some(repo));
                    format!("{repo}: listing its tags…")
                }
            };
            return vec![text("Repository", &body)];
        }
        if let Some(rest) = key.strip_prefix("rt/") {
            let body = match rest.split_once('/') {
                Some((server, repo_tag)) => match repo_tag.rsplit_once(':') {
                    Some((repo, tag)) => format!(
                        "{}\n\nPull it with the toolbar's Pull, or a double-click.",
                        super::registry::reference(server, repo, tag)
                    ),
                    None => String::new(),
                },
                None => String::new(),
            };
            return vec![text("Tag", &body)];
        }
        if key == "docker/registries" {
            return vec![text(
                "Registries",
                "The registries in Docker's settings (Add Registry…), and those Docker has credentials for (docker login).",
            )];
        }
        // The other groups: nothing of their own.
        if key.starts_with("docker/") {
            return Vec::new();
        }
        // A Compose project: its services' logs together, and what it is.
        if let Some(p) = key.strip_prefix("p/") {
            let p = p.to_string();
            self.follow(&format!("p/{p}"));
            let mut tabs = Vec::new();
            if let Some(l) = &self.log {
                tabs.push(ServiceTab::Log {
                    title: "Log".into(),
                    doc: l.doc.clone(),
                });
            }
            let cs = self.project(&p);
            let label = |k: &str| {
                cs.first()
                    .and_then(|c| c.label(k))
                    .unwrap_or("")
                    .replace(',', "\n    ")
            };
            let mut body = format!(
                "Compose project {p}\n\nFiles:\n    {}\nFolder:\n    {}\n\nServices:\n",
                label("com.docker.compose.project.config_files"),
                label("com.docker.compose.project.working_dir"),
            );
            for c in &cs {
                let service = c.compose().map_or("", |(_, s)| s);
                body.push_str(&format!("    {service}: {} ({})\n", c.name, c.status));
            }
            tabs.push(text("Compose", &body));
            return tabs;
        }
        let inspect = |kind: &str, id: &str| Job::Inspect {
            key: key.to_string(),
            args: vec![kind.to_string(), "inspect".into(), id.to_string()],
        };
        let mut jobs = Vec::new();
        let mut tabs = Vec::new();
        let inspected = self.inspected.get(key).cloned();
        if inspected.is_none() {
            let job = if let Some(id) = key.strip_prefix("c/") {
                Some(inspect("container", id))
            } else if let Some(id) = image_id(key) {
                Some(inspect("image", id))
            } else if let Some(id) = key.strip_prefix("n/") {
                Some(inspect("network", id))
            } else {
                key.strip_prefix("v/").map(|name| inspect("volume", name))
            };
            jobs.extend(job);
        }
        let loading = vec![vec!["Loading…".to_string()]];
        let rows_or = |f: fn(&Inspected) -> Vec<Vec<String>>| {
            inspected.as_ref().map_or_else(|| loading.clone(), f)
        };
        if let Some(id) = key.strip_prefix("c/") {
            let id = id.to_string();
            let running = self.container(&id).is_some_and(cli::Container::running);
            self.follow(&id);
            if let Some(l) = &self.log {
                tabs.push(ServiceTab::Log {
                    title: "Log".into(),
                    doc: l.doc.clone(),
                });
            }
            // Files: the folder's entries, `..` first below the top.
            let path = self.paths.get(&id).cloned().unwrap_or_else(|| "/".into());
            tabs.push(if !running {
                text("Files", "Start the container to see its files.")
            } else {
                match self.files.get(&id) {
                    Some(Ok(entries)) => {
                        let mut rows = Vec::new();
                        if path != "/" {
                            rows.push(vec![
                                "..".to_string(),
                                String::new(),
                                String::new(),
                                String::new(),
                            ]);
                        }
                        rows.extend(entries.iter().map(|e| {
                            let name = match &e.link {
                                Some(t) => format!("{} → {t}", e.name),
                                None if e.dir => format!("{}/", e.name),
                                None => e.name.clone(),
                            };
                            vec![name, e.size.clone(), e.modified.clone(), e.mode.clone()]
                        }));
                        table(
                            "Files",
                            &[&format!("Name ({path})"), "Size", "Modified", "Permissions"],
                            rows,
                        )
                    }
                    Some(Err(e)) => text("Files", &format!("Can't list {path}: {e}")),
                    None => {
                        jobs.push(Job::Files {
                            id: id.clone(),
                            path: path.clone(),
                        });
                        text("Files", "Loading…")
                    }
                }
            });
            tabs.push(if !running {
                text("Processes", "Start the container to see its processes.")
            } else {
                match self.tops.get(&id) {
                    Some(Ok((cols, rows))) => ServiceTab::Table {
                        title: "Processes".into(),
                        columns: cols.clone(),
                        rows: rows.clone(),
                    },
                    Some(Err(e)) => text("Processes", e),
                    None => {
                        jobs.push(Job::Top { id: id.clone() });
                        text("Processes", "Loading…")
                    }
                }
            });
            tabs.push(table(
                "Environment Variables",
                &["Name", "Value"],
                rows_or(|i| i.env.clone()),
            ));
            tabs.push(table(
                "Port Bindings",
                &["Container Port", "Host"],
                rows_or(|i| i.ports.clone()),
            ));
            tabs.push(table(
                "Volume Bindings",
                &["Source", "Destination", "Type", "Mode"],
                rows_or(|i| i.mounts.clone()),
            ));
        }
        if let Some(id) = image_id(key) {
            let id = id.to_string();
            tabs.push(match self.histories.get(&id) {
                Some(Ok((cols, rows))) => ServiceTab::Table {
                    title: "Layers".into(),
                    columns: cols.clone(),
                    rows: rows.clone(),
                },
                Some(Err(e)) => text("Layers", e),
                None => {
                    jobs.push(Job::History { id });
                    text("Layers", "Loading…")
                }
            });
        }
        tabs.push(table(
            "Labels",
            &["Name", "Value"],
            rows_or(|i| i.labels.clone()),
        ));
        tabs.push(text(
            "Inspection",
            inspected.as_ref().map_or("Loading…", |i| i.json.as_str()),
        ));
        for j in jobs {
            self.send(j);
        }
        tabs
    }

    fn row_chosen(&mut self, _tree: &mut WidgetTree, key: &str, tab: &str, row: usize) {
        let Some(id) = key.strip_prefix("c/") else {
            return;
        };
        if tab != "Files" {
            return;
        }
        let path = self.paths.get(id).cloned().unwrap_or_else(|| "/".into());
        let Some(Ok(entries)) = self.files.get(id) else {
            return;
        };
        let up = path != "/";
        let next = if up && row == 0 {
            Some(cli::parent(&path))
        } else {
            let e = entries.get(row - usize::from(up)).cloned();
            match e {
                // A folder, or a link (perhaps to one): into it.
                Some(e) if e.dir || e.link.is_some() => Some(cli::join(&path, &e.name)),
                Some(e) => {
                    self.send(Job::CopyOut {
                        id: id.to_string(),
                        path: cli::join(&path, &e.name),
                    });
                    None
                }
                None => None,
            }
        };
        if let Some(p) = next {
            self.paths.insert(id.to_string(), p);
            self.files.remove(id);
            self.details_dirty = true;
        }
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
                                self.tops.remove(&c.id);
                                self.files.remove(&c.id);
                                if self.selected.as_deref() == Some(&format!("c/{}", c.id)) {
                                    self.details_dirty = true;
                                }
                            }
                        }
                    }
                    // The same answer again (a poll, every few seconds)
                    // changes nothing: rebuilding the details would lay the
                    // window out again, even with Services closed.
                    if before.as_ref() != Some(&s) {
                        self.changed = true;
                        self.details_dirty |= self.selected.as_deref() == Some("docker");
                    }
                    self.snapshot = Some(s);
                }
                Out::Notice(e) => self.requests.push(ServiceRequest::Notice(e)),
                Out::Inspected(key, i) => {
                    if self.selected.as_ref() == Some(&key) {
                        self.details_dirty = true;
                    }
                    self.inspected.insert(key, i);
                }
                Out::Files(id, path, r) => {
                    if self.paths.get(&id).map_or("/", String::as_str) == path {
                        self.files.insert(id.clone(), r);
                        if self.selected.as_deref() == Some(&format!("c/{id}")) {
                            self.details_dirty = true;
                        }
                    }
                }
                Out::Top(id, r) => {
                    self.tops.insert(id.clone(), r);
                    if self.selected.as_deref() == Some(&format!("c/{id}")) {
                        self.details_dirty = true;
                    }
                }
                Out::History(id, r) => {
                    self.histories.insert(id.clone(), r);
                    if self
                        .selected
                        .as_deref()
                        .is_some_and(|k| image_id(k) == Some(&id))
                    {
                        self.details_dirty = true;
                    }
                }
                Out::LoggedIn(l) => {
                    if l != self.logged {
                        self.logged = l;
                        self.changed = true;
                    }
                }
                Out::Repos(server, r) => {
                    if self.selected.as_deref() == Some(&format!("r/{server}")) {
                        self.details_dirty = true;
                    }
                    self.repos.insert(server, r);
                    self.changed = true;
                }
                Out::Tags(server, repo, r) => {
                    if self.selected.as_deref() == Some(&format!("rr/{server}/{repo}")) {
                        self.details_dirty = true;
                    }
                    self.tags.insert((server, repo), r);
                    self.changed = true;
                }
                Out::Copied(Ok(path)) => self.requests.push(ServiceRequest::Open(path)),
                Out::Copied(Err(e)) => self.requests.push(ServiceRequest::Notice(e)),
                Out::PullLine(line, err) => {
                    let mut doc = self.pull_log.borrow_mut();
                    let kind = if err { Kind::Err } else { Kind::Out };
                    doc.write(&line, kind);
                    doc.write("\n", kind);
                }
                Out::PullDone(said, r) => {
                    self.requests.push(ServiceRequest::Notice(match r {
                        Ok(()) => said,
                        Err(e) => format!("Can't {said}: {}", first_line(&e)),
                    }));
                    self.send(Job::Refresh);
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
        // A dialog's fields filled in.
        if let Some(f) = self.form.take() {
            match f.choice.get() {
                Some(0) => {
                    tree.close_overlay(f.dialog);
                    let v = |i: usize| f.values[i].borrow().trim().to_string();
                    match &f.kind {
                        FormKind::Pull => {
                            let image = v(0);
                            if !image.is_empty() {
                                self.pull(&image);
                            }
                        }
                        FormKind::Push(image) => {
                            let target = v(0);
                            if !target.is_empty() {
                                let tag = if target != *image {
                                    vec![vec!["tag".to_string(), image.clone(), target.clone()]]
                                } else {
                                    Vec::new()
                                };
                                self.transfer(
                                    tag,
                                    vec!["push".into(), target.clone()],
                                    format!("Pushed {target}"),
                                    format!("push {target}"),
                                );
                            }
                        }
                        FormKind::Login(server) => {
                            let (user, secret) = (v(0), f.values[1].borrow().clone());
                            if let Some(d) = self.docker.lock().unwrap().clone() {
                                let (out, waker, server) =
                                    (self.out_tx.clone(), self.waker.clone(), server.clone());
                                std::thread::Builder::new()
                                    .name("docker-login".into())
                                    .spawn(move || {
                                        let r = d.run_with_input(
                                            &[
                                                "login",
                                                &server,
                                                "--username",
                                                &user,
                                                "--password-stdin",
                                            ],
                                            &secret,
                                        );
                                        let said = match r {
                                            Ok(_) => Out::Notice(format!("Logged in to {server}")),
                                            Err(e) => Out::Notice(format!(
                                                "Can't log in to {server}: {}",
                                                first_line(&e)
                                            )),
                                        };
                                        let _ = out.send(said);
                                        let _ =
                                            out.send(Out::LoggedIn(super::registry::logged_in()));
                                        if let Some(w) = waker {
                                            w.wake();
                                        }
                                    })
                                    .expect("spawn docker login");
                            }
                        }
                        FormKind::Create(image) => {
                            let spec = cli::RunSpec {
                                image: image.clone(),
                                name: v(0),
                                ports: v(1),
                                env: v(2),
                                volumes: v(3),
                                command: v(4),
                                remove: f.remove.get(),
                            };
                            let args = spec.args();
                            let a: Vec<&str> = args.iter().map(String::as_str).collect();
                            self.run(&a, &format!("create a container from {image}"));
                        }
                    }
                }
                Some(_) => tree.close_overlay(f.dialog),
                None if tree.is_overlay(f.dialog) => self.form = Some(f),
                None => {}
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

    /// The poll every few seconds, answered as before, changes nothing:
    /// the window isn't laid out again for it.
    #[test]
    fn the_same_answer_again_changes_nothing() {
        let mut tree = WidgetTree::new();
        for answer in [Ok(snapshot()), Err("no daemon".to_string())] {
            let mut p = DockerProvider::new();
            p.details("docker");
            let mut poll = |p: &mut DockerProvider, s: Result<Snapshot, String>| {
                p.out_tx.send(Out::Snapshot(s)).unwrap();
                p.poll(&mut tree);
                (p.nodes().is_some(), p.details_changed())
            };
            assert_eq!(poll(&mut p, answer.clone()), (true, true));
            assert_eq!(poll(&mut p, answer.clone()), (false, false));
            // A different one does.
            let other = Err("gone".to_string());
            assert_eq!(poll(&mut p, other), (true, true));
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
                ("Volumes", Some("1")),
                ("Registries", Some("0"))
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
        // A Compose project's containers under it, with its actions and
        // `docker compose` for it (its files, when they're still there).
        let dir = std::env::temp_dir().join(format!("oxide-compose-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("compose.yaml");
        std::fs::write(&file, "services: {}\n").unwrap();
        let mut snap = snapshot();
        snap.containers.push(cli::Container {
            id: "c3".into(),
            name: "shop-web-1".into(),
            state: "running".into(),
            status: "Up 1 minute".into(),
            labels: vec![
                ("com.docker.compose.project".into(), "shop".into()),
                ("com.docker.compose.service".into(), "web".into()),
                (
                    "com.docker.compose.project.config_files".into(),
                    file.display().to_string(),
                ),
                (
                    "com.docker.compose.project.working_dir".into(),
                    dir.display().to_string(),
                ),
            ],
            ..Default::default()
        });
        p.snapshot = Some(Ok(snap));
        p.changed = true;
        let root = &p.nodes().unwrap()[0];
        let first = &root.children[0].children[0];
        assert_eq!(
            (first.key.as_str(), first.label.as_str()),
            ("p/shop", "shop")
        );
        assert_eq!(first.detail.as_deref(), Some("1 · 1 running"));
        assert_eq!(first.children[0].label, "shop-web-1");
        let on = |key: &str, id: &str| {
            p.actions(key)
                .into_iter()
                .find(|a| a.id == id)
                .map(|a| a.enabled)
        };
        assert_eq!(on("p/shop", "up"), Some(false), "all of it is up");
        assert_eq!(on("p/shop", "stop"), Some(true));
        assert_eq!(on("p/shop", "open"), Some(true));
        assert_eq!(
            p.compose_args("shop"),
            [
                "compose".to_string(),
                "-p".into(),
                "shop".into(),
                "-f".into(),
                file.display().to_string(),
                "--project-directory".into(),
                dir.display().to_string()
            ]
        );
        let _ = std::fs::remove_dir_all(&dir);
        // A daemon away: a word in red (the row keeps its name), and why
        // with what to do in its details.
        let err = "failed to connect to the docker API at unix:///x.sock; check if the path is correct and if the daemon is running: dial unix /x.sock: connect: no such file or directory";
        p.snapshot = Some(Err(err.into()));
        p.changed = true;
        let root = &p.nodes().unwrap()[0];
        assert_eq!(root.detail.as_deref(), Some("Not running"));
        assert!(root.children.is_empty());
        let tabs = p.details("docker");
        let [
            ServiceTab::Message {
                heading,
                text,
                buttons,
                detail,
                ..
            },
        ] = &tabs[..]
        else {
            panic!("not one message: {}", tabs.len());
        };
        assert_eq!(heading, "Docker isn't running");
        assert!(text.starts_with("Start Docker"));
        assert_eq!(detail, err);
        assert_eq!(buttons[0], ("refresh".to_string(), "Try Again".to_string()));
        assert_eq!(buttons[1].0, "settings");
        assert_eq!(
            why("Docker isn't installed: set its path in Settings").short,
            "Not installed"
        );
        assert_eq!(
            why("permission denied while trying to connect").short,
            "Permission denied"
        );
        assert_eq!(why("context \"x\" does not exist").short, "No such context");
        assert_eq!(why("something else").short, "Can't connect");
    }
}
