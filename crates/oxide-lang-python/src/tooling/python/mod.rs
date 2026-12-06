//! The Python profile (D-070, ADR 0006, D-524): a project's environment
//! and packages, as PyCharm has them. The language itself (grammar,
//! pyright and Ruff, runnables, run types, debugpy) is `oxide-lang-python`;
//! this detects a Python project (`pyproject.toml`, `setup.py`,
//! `setup.cfg`, `requirements.txt`, `Pipfile`, `uv.lock`, `poetry.lock`)
//! and adds:
//! - **the interpreter** (Settings ▸ Languages & Frameworks ▸ Python):
//!   Automatic (the project's `.venv`, else Poetry's environment for it,
//!   asked of `poetry env info`), or a path. Run configurations and pyright
//!   use it; pyright restarts when it changes;
//! - a **Python Packages** tool window on the right: the environment (its
//!   Python, what made it, which tool manages it), the declared
//!   dependencies with the version installed (or not installed), and
//!   everything installed. Read from files, no Python run; again when the
//!   project's files change, after Sync, and on demand;
//! - **Sync Python Environment**: `uv sync`, `poetry install`, or pip
//!   (`-r requirements.txt`, else `-e .`) in the environment; and **Create
//!   Virtual Environment** (`uv venv`, else `python -m venv .venv`): steps
//!   in the Build tool window's Sync tab;
//! - virtual environments and tools' caches left out of the project view
//!   and search.

mod env;
mod window;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use oxide_ui::Waker;
use oxide_ui::kit::{Action, WidgetTree};
use oxide_workbench::profile::{
    BackgroundTask, BuildEvent, Contributions, LanguageProfile, OutputKind, TaskProgress,
    run_cancellable,
};
use oxide_workbench::settings::{SettingDef, Settings};
use oxide_workbench::{Anchor, ToolWindow};

use env::Manager;

/// Read the environment and dependencies again.
pub const REFRESH: Action = Action::new("python.refreshPackages");
/// Install what the project declares, with its tool.
pub const SYNC: Action = Action::new("python.syncEnvironment");
/// Make the project's `.venv`.
pub const CREATE_VENV: Action = Action::new("python.createVirtualEnvironment");
/// Stop what's under way (the Build window's Stop, D-254).
pub const STOP: Action = Action::new("python.syncStop");

const PAGE: &str = "Languages & Frameworks/Python";
const INTERPRETER: &str = "python.interpreter";

/// Files whose changes mean reading the project again.
const MANIFESTS: &[&str] = &[
    "pyproject.toml",
    "setup.py",
    "setup.cfg",
    "uv.lock",
    "poetry.lock",
    "Pipfile",
    "pyvenv.cfg",
];

fn icon(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct PythonProfile;

impl LanguageProfile for PythonProfile {
    fn docs(&self) -> Vec<oxide_workbench::docs::DocPage> {
        vec![
            oxide_workbench::docs::page(
                "profile-python",
                include_str!("../../../docs/profile-python.md"),
            )
            .with_screenshots(crate::doc_shots::SCREENSHOTS),
        ]
    }

    fn id(&self) -> &'static str {
        "python"
    }

    fn name(&self) -> &'static str {
        "Python"
    }

    fn detect(&self, root: &Path) -> bool {
        [
            "pyproject.toml",
            "setup.py",
            "setup.cfg",
            "requirements.txt",
            "Pipfile",
            "uv.lock",
            "poetry.lock",
        ]
        .iter()
        .any(|m| root.join(m).is_file())
    }

    /// A file opens the nearest folder above it that's a Python project.
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        file.ancestors()
            .skip(1)
            .find(|d| self.detect(d))
            .map(Path::to_path_buf)
    }

    fn activate(&self, root: &Path) -> Contributions {
        let view: Rc<window::View> = Rc::default();
        let shown = view.clone();
        Contributions {
            // File nesting (S22): the lock files under their manifest.
            nested_files: vec![
                "pyproject.toml: poetry.lock; uv.lock; pdm.lock; Pipfile.lock",
                "Pipfile: Pipfile.lock",
            ],
            excluded_dirs: vec![
                ".venv",
                "venv",
                "__pycache__",
                ".pytest_cache",
                ".mypy_cache",
                ".ruff_cache",
                ".tox",
                ".nox",
            ],
            settings: vec![SettingDef::text(
                INTERPRETER,
                "Python interpreter (empty: Automatic, the project's .venv or Poetry's environment)",
                PAGE,
                "",
            )],
            tool_windows: vec![ToolWindow {
                controls: oxide_workbench::Controls {
                    custom: vec![
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::refresh().clone(),
                            title: "Refresh".into(),
                            action: REFRESH,
                        },
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::run_run().clone(),
                            title: "Sync Python Environment".into(),
                            action: SYNC,
                        },
                    ],
                    ..Default::default()
                },
                id: "python.packages".into(),
                title: "Python Packages".into(),
                anchor: Anchor::Right,
                icon: Some(icon(include_bytes!("../../../icons/pythonPackages.svg"))),
                stripe_label: "Python".into(),
                keys: None,
                open: false,
                title_widget: None,
                title_accessory: None,
                content: Box::new(move |tree: &mut WidgetTree, _| {
                    window::content(tree, shown.clone())
                }),
            }],
            actions: vec![
                (REFRESH, "Refresh Python Packages".into(), None),
                (SYNC, "Sync Python Environment".into(), None),
                (CREATE_VENV, "Create Virtual Environment".into(), None),
            ],
            tasks: vec![Box::new(PythonEnv::new(root.to_path_buf(), view))],
            ..Default::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Job {
    Read,
    Sync,
    Create,
}

enum Msg {
    Event(BuildEvent),
    /// What was read, and Poetry's environment for the project, if asked.
    Read(window::State, Option<PathBuf>),
}

/// A tool where uv's, pipx's and Poetry's installers put it, else on PATH.
fn tool(name: &str) -> Option<PathBuf> {
    oxide_workbench::agents::find_program(name).or_else(|| {
        let home = PathBuf::from(std::env::var_os("HOME")?);
        [".local/bin", ".cargo/bin"]
            .iter()
            .map(|d| home.join(d).join(name))
            .find(|p| p.is_file())
    })
}

struct PythonEnv {
    root: PathBuf,
    view: Rc<window::View>,
    rx: Option<Receiver<Msg>>,
    job: Job,
    events: Vec<BuildEvent>,
    actions: Vec<Action>,
    cancel: Arc<AtomicBool>,
    /// The interpreter chosen in Settings (empty: Automatic).
    chosen: String,
    /// Poetry's environment for the project, found by a read.
    poetry_env: Option<PathBuf>,
    /// The interpreter last given to the language (to restart pyright when
    /// it changes).
    told: Option<String>,
    waker: Option<Waker>,
}

impl PythonEnv {
    fn new(root: PathBuf, view: Rc<window::View>) -> Self {
        Self {
            root,
            view,
            rx: None,
            job: Job::Read,
            events: Vec::new(),
            actions: Vec::new(),
            cancel: Default::default(),
            chosen: String::new(),
            poetry_env: None,
            told: None,
            waker: None,
        }
    }

    /// The project's interpreter: the chosen one, else the project's
    /// `.venv`, else Poetry's environment.
    fn interpreter(&self) -> Option<PathBuf> {
        if !self.chosen.is_empty() {
            return Some(PathBuf::from(&self.chosen));
        }
        env::in_project(&self.root)
            .and_then(|d| env::environment(&d))
            .map(|e| e.python)
            .or_else(|| {
                self.poetry_env
                    .as_ref()
                    .and_then(|d| env::environment(d))
                    .map(|e| e.python)
            })
    }

    /// Give the language the project's interpreter; a change restarts the
    /// language servers so pyright sees it (pyright reads it on start).
    fn tell(&mut self) {
        let chosen = if self.chosen.is_empty() {
            // Automatic: the language finds `.venv` itself; Poetry's
            // environment elsewhere it can't.
            self.poetry_env
                .as_ref()
                .filter(|_| env::in_project(&self.root).is_none())
                .and_then(|d| env::environment(d))
                .map(|e| e.python.to_string_lossy().into_owned())
                .unwrap_or_default()
        } else {
            self.chosen.clone()
        };
        crate::run::set_project_interpreter(&chosen);
        let now = self
            .interpreter()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        if self.told.as_ref().is_some_and(|t| *t != now) {
            self.actions
                .push(oxide_ui::kit::actions::RESTART_LANGUAGE_SERVERS);
        }
        self.told = Some(now);
    }

    fn spawn(&mut self, job: Job, waker: Waker) {
        self.cancel.store(true, Ordering::Relaxed);
        let cancel: Arc<AtomicBool> = Default::default();
        self.cancel = cancel.clone();
        self.job = job;
        let (tx, rx) = channel();
        let root = self.root.clone();
        let python = self.interpreter();
        let chosen = self.chosen.clone();
        std::thread::Builder::new()
            .name("python-env".into())
            .spawn(move || {
                let send = |e: BuildEvent| {
                    let _ = tx.send(Msg::Event(e));
                    waker.wake();
                };
                let manager = env::manager(&root);
                if job != Job::Read {
                    let failed = run_job(job, manager, &root, python.as_deref(), &cancel, &send);
                    send(BuildEvent::Finished {
                        ok: failed.is_none(),
                        message: failed,
                    });
                }
                // Poetry keeps its environments outside the project unless
                // told otherwise: ask it where (Automatic only).
                let poetry_env = (chosen.is_empty()
                    && manager == Manager::Poetry
                    && env::in_project(&root).is_none())
                .then(|| tool("poetry"))
                .flatten()
                .and_then(|poetry| {
                    let out = run_cancellable(
                        std::process::Command::new(poetry)
                            .args(["env", "info", "--path"])
                            .current_dir(&root),
                        &cancel,
                    )
                    .ok()?;
                    let p = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    (out.status.success() && !p.is_empty()).then(|| PathBuf::from(p))
                });
                let env_dir = if !chosen.is_empty() {
                    Path::new(&chosen)
                        .parent()
                        .and_then(Path::parent)
                        .map(Path::to_path_buf)
                } else {
                    env::in_project(&root).or_else(|| poetry_env.clone())
                };
                let state = window::State {
                    env: env_dir.and_then(|d| env::environment(&d)),
                    deps: env::dependencies(&root),
                    manager,
                };
                let _ = tx.send(Msg::Read(state, poetry_env));
                waker.wake();
            })
            .expect("spawn python-env");
        self.rx = Some(rx);
    }
}

/// Run Sync or Create, each command a step in the Build window; why it
/// failed, if it did.
fn run_job(
    job: Job,
    manager: Manager,
    root: &Path,
    python: Option<&Path>,
    cancel: &AtomicBool,
    send: &dyn Fn(BuildEvent),
) -> Option<String> {
    let name = root
        .file_name()
        .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
    send(BuildEvent::Started {
        view: "Sync".into(),
        title: match job {
            Job::Create => format!("Create virtual environment: {name}"),
            _ => format!("Sync Python environment: {name}"),
        },
        rerun: Some(if job == Job::Create {
            CREATE_VENV
        } else {
            SYNC
        }),
        stop: Some(STOP),
    });
    let system = || PathBuf::from(if cfg!(windows) { "python" } else { "python3" });
    let (program, args): (PathBuf, Vec<&str>) = match (job, manager) {
        (Job::Create, Manager::Uv) => match tool("uv") {
            Some(uv) => (uv, vec!["venv"]),
            None => (system(), vec!["-m", "venv", ".venv"]),
        },
        (Job::Create, _) => (system(), vec!["-m", "venv", ".venv"]),
        (_, Manager::Uv) => match tool("uv") {
            Some(uv) => (uv, vec!["sync"]),
            None => return Some("uv isn't installed (https://docs.astral.sh/uv/)".into()),
        },
        (_, Manager::Poetry) => match tool("poetry") {
            Some(p) => (p, vec!["install"]),
            None => return Some("Poetry isn't installed (https://python-poetry.org/)".into()),
        },
        (_, Manager::Pip) => {
            let Some(py) = python else {
                return Some("No virtual environment: create one first".into());
            };
            let args = if root.join("requirements.txt").is_file() {
                vec!["-m", "pip", "install", "-r", "requirements.txt"]
            } else if root.join("pyproject.toml").is_file() || root.join("setup.py").is_file() {
                vec!["-m", "pip", "install", "-e", "."]
            } else {
                return Some("Nothing to install: no requirements.txt or project file".into());
            };
            (py.to_path_buf(), args)
        }
    };
    send(BuildEvent::Step {
        id: 1,
        title: format!(
            "{} {}",
            program
                .file_name()
                .map_or(String::new(), |n| n.to_string_lossy().into_owned()),
            args.join(" ")
        ),
    });
    send(BuildEvent::Output {
        text: format!("{} {}\n", program.display(), args.join(" ")),
        kind: OutputKind::Command,
    });
    let t = Instant::now();
    let out = run_cancellable(
        std::process::Command::new(&program)
            .args(&args)
            .current_dir(root),
        cancel,
    );
    let ok = matches!(&out, Ok(o) if o.status.success());
    match &out {
        Ok(o) => {
            for (bytes, kind) in [(&o.stdout, OutputKind::Out), (&o.stderr, OutputKind::Err)] {
                if !bytes.is_empty() {
                    send(BuildEvent::Output {
                        text: String::from_utf8_lossy(bytes).into_owned(),
                        kind,
                    });
                }
            }
        }
        Err(e) => send(BuildEvent::Output {
            text: format!("can't run {}: {e}\n", program.display()),
            kind: OutputKind::Err,
        }),
    }
    send(BuildEvent::StepDone {
        id: 1,
        ok,
        ms: t.elapsed().as_secs_f32() * 1000.0,
    });
    (!ok).then(|| {
        if cancel.load(Ordering::Relaxed) {
            "stopped".into()
        } else {
            format!("{} failed", args.first().copied().unwrap_or("it"))
        }
    })
}

impl BackgroundTask for PythonEnv {
    fn start(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
        self.spawn(Job::Read, waker);
    }

    fn poll(&mut self, tree: &mut WidgetTree) -> Option<String> {
        let mut read = None;
        while let Some(msg) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match msg {
                Msg::Event(e) => self.events.push(e),
                Msg::Read(state, poetry) => {
                    read = Some((state, poetry));
                    self.rx = None;
                }
            }
        }
        if let Some((state, poetry)) = read {
            self.poetry_env = poetry;
            *self.view.state.borrow_mut() = Some(state);
            self.view.dirty.set(true);
            self.tell();
        }
        window::sync(tree, &self.view);
        None
    }

    fn take_opens(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.view.opens.borrow_mut())
    }

    fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    fn build_events(&mut self) -> Vec<BuildEvent> {
        std::mem::take(&mut self.events)
    }

    fn progress(&self) -> Option<TaskProgress> {
        self.rx.is_some().then(|| TaskProgress {
            title: match self.job {
                Job::Read => "Reading the Python environment".into(),
                Job::Sync => "Syncing the Python environment".into(),
                Job::Create => "Creating a virtual environment".into(),
            },
            detail: None,
            fraction: None,
        })
    }

    fn settings_changed(&mut self, settings: &Settings) {
        let chosen = settings.text(INTERPRETER).trim().to_string();
        if chosen != self.chosen {
            self.chosen = chosen;
            self.tell();
            if let Some(w) = self.waker.clone() {
                self.spawn(Job::Read, w);
            }
        }
    }

    /// A project file changed (or an environment was made): read again.
    fn files_changed(&mut self, paths: &[PathBuf], waker: &Waker) {
        let relevant = paths.iter().any(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                MANIFESTS.contains(&n) || (n.starts_with("requirements") && n.ends_with(".txt"))
            })
        });
        if relevant && self.rx.is_none() {
            self.spawn(Job::Read, waker.clone());
        }
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        let job = if *action == REFRESH {
            Job::Read
        } else if *action == SYNC {
            Job::Sync
        } else if *action == CREATE_VENV {
            Job::Create
        } else if *action == STOP {
            self.cancel.store(true, Ordering::Relaxed);
            return self.rx.is_some();
        } else {
            return false;
        };
        self.spawn(job, waker.clone());
        true
    }
}
