//! The Go profile (D-070, ADR 0006, D-418): Go modules and workspaces, as
//! GoLand has them. The language itself (grammars, gopls, runnables,
//! Delve) is `oxide-lang-go`; this detects a `go.mod` or `go.work` and
//! adds:
//! - a **Go Modules** tool window on the right: each module (its Go
//!   version), its packages (commands, and which have tests) and its
//!   requirements (versions, indirect ones, replacements);
//! - **sync**: `go mod edit -json` for each module (a workspace's from
//!   `go work edit -json`), then `go list -find` for the packages, on a
//!   worker, on start, when a `go.mod` or `go.work` changes and on demand,
//!   its steps in the Build tool window's Sync tab (D-252). Nothing is
//!   built, and imports aren't resolved (`-find`);
//! - **Tidy** (`go mod tidy`) and **Download** (`go mod download`) for
//!   every module, as GoLand's actions, then a sync;
//! - `testdata` folders as test resources (the go tool ignores them).

mod window;

use std::collections::HashMap;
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
use serde_json::Value;

/// Sync the Go Modules window with the modules' files.
pub const SYNC: Action = Action::new("go.sync");
/// Stop the sync (or tidy) under way (the Build window's Stop, D-254).
pub const SYNC_STOP: Action = Action::new("go.syncStop");
/// `go mod tidy` in every module, then a sync.
pub const TIDY: Action = Action::new("go.modTidy");
/// `go mod download` in every module (the module cache filled for
/// offline work), then a sync.
pub const DOWNLOAD: Action = Action::new("go.modDownload");

const PAGE: &str = "Languages & Frameworks/Go/Go Modules";

/// A bundled icon (our own SVGs: parsing can't fail at run time).
fn icon(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct GoProfile;

impl LanguageProfile for GoProfile {
    fn docs(&self) -> Vec<oxide_workbench::docs::DocPage> {
        vec![
            oxide_workbench::docs::page("profile-go", include_str!("../../../docs/profile-go.md"))
                .with_screenshots(crate::doc_shots::SCREENSHOTS),
        ]
    }

    fn id(&self) -> &'static str {
        "go"
    }

    fn name(&self) -> &'static str {
        "Go"
    }

    fn detect(&self, root: &Path) -> bool {
        root.join("go.mod").is_file() || root.join("go.work").is_file()
    }

    /// A file opens its workspace, else its module (GoLand opens the
    /// folder it's given; this is the folder gopls loads).
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        crate::module_root(file).filter(|r| self.detect(r))
    }

    fn activate(&self, root: &Path) -> Contributions {
        let view: Rc<window::View> = Rc::default();
        *view.root_name.borrow_mut() = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let shown = view.clone();
        Contributions {
            // File nesting (S22): the lock files under their manifest.
            nested_files: vec!["go.mod: go.sum; go.work.sum", "go.work: go.work.sum"],
            folder_kinds: vec![folder_kind],
            settings: vec![SettingDef::bool(
                "go.sync_on_change",
                "Sync when go.mod or go.work changes",
                PAGE,
                true,
            )],
            tool_windows: vec![ToolWindow {
                controls: oxide_workbench::Controls {
                    custom: vec![
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::refresh().clone(),
                            title: "Sync Go Modules".into(),
                            action: SYNC,
                        },
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::general_expand_all().clone(),
                            title: "Expand All  ⌘=".into(),
                            action: oxide_ui::kit::actions::EXPAND_ALL,
                        },
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::general_collapse_all().clone(),
                            title: "Collapse All  ⌘-".into(),
                            action: oxide_ui::kit::actions::COLLAPSE_ALL,
                        },
                    ],
                    ..Default::default()
                },
                id: "go.modules".into(),
                title: "Go Modules".into(),
                anchor: Anchor::Right,
                icon: Some(icon(include_bytes!("../../../icons/goModules.svg"))),
                stripe_label: "Go".into(),
                keys: None,
                open: false,
                title_widget: None,
                title_accessory: None,
                content: Box::new(move |tree: &mut WidgetTree, _| {
                    window::content(tree, shown.clone())
                }),
            }],
            actions: vec![
                (SYNC, "Sync Go Modules".into(), None),
                (TIDY, "Go Mod Tidy".into(), None),
                (DOWNLOAD, "Go Mod Download".into(), None),
            ],
            tasks: vec![Box::new(GoSync::new(root.to_path_buf(), view))],
            ..Default::default()
        }
    }
}

/// `testdata` folders: the go tool ignores them, and tests read them.
fn folder_kind(name: &str, _siblings: &[&str]) -> Option<oxide_ui::tree::FolderKind> {
    (name == "testdata").then_some(oxide_ui::tree::FolderKind::TestResources)
}

/// A module, as its `go.mod` says, with the packages found in it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Module {
    pub path: String,
    pub dir: PathBuf,
    /// The `go` line's version.
    pub go: String,
    pub packages: Vec<Package>,
    pub requires: Vec<Require>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Package {
    pub import_path: String,
    /// Its `package` clause's name (`main` for a command).
    pub name: String,
    pub dir: PathBuf,
    /// The file it opens to: its first source file, else its first test.
    pub file: Option<PathBuf>,
    pub tests: bool,
    /// Why it couldn't be loaded, if it couldn't.
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Require {
    pub path: String,
    pub version: String,
    pub indirect: bool,
    /// What a `replace` line swaps in: a module path and version, or a
    /// folder.
    pub replace: Option<String>,
}

/// A module from `go mod edit -json` (no packages yet).
pub(crate) fn parse_mod(json: &str, dir: &Path) -> Result<Module, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("go.mod as JSON: {e}"))?;
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let replaces: Vec<(String, String, String)> = v["Replace"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let new = match r["New"]["Version"].as_str() {
                Some(ver) => format!("{} {ver}", s(&r["New"]["Path"])),
                None => s(&r["New"]["Path"]),
            };
            (s(&r["Old"]["Path"]), s(&r["Old"]["Version"]), new)
        })
        .collect();
    let requires = v["Require"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            let (path, version) = (s(&r["Path"]), s(&r["Version"]));
            // A replacement of every version, or of this one.
            let replace = replaces
                .iter()
                .find(|(old, v, _)| *old == path && (v.is_empty() || *v == version))
                .map(|(_, _, new)| new.clone());
            Require {
                path,
                version,
                indirect: r["Indirect"].as_bool().unwrap_or(false),
                replace,
            }
        })
        .collect();
    Ok(Module {
        path: s(&v["Module"]["Path"]),
        dir: dir.to_path_buf(),
        go: s(&v["Go"]),
        packages: Vec::new(),
        requires,
    })
}

/// A workspace's modules' folders, from `go work edit -json`.
pub(crate) fn parse_work(json: &str) -> Result<Vec<String>, String> {
    let v: Value = serde_json::from_str(json).map_err(|e| format!("go.work as JSON: {e}"))?;
    Ok(v["Use"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|u| u["DiskPath"].as_str().map(str::to_string))
        .collect())
}

/// Packages from `go list -json` (one object after another), each with its
/// module's folder.
pub(crate) fn parse_packages(text: &str) -> Vec<(Option<PathBuf>, Package)> {
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    serde_json::Deserializer::from_str(text)
        .into_iter::<Value>()
        .map_while(Result::ok)
        // A pattern that matched nothing comes back without a folder.
        .filter(|v| v["Dir"].as_str().is_some_and(|d| !d.is_empty()))
        .map(|v| {
            let dir = PathBuf::from(s(&v["Dir"]));
            let names = |key: &str| {
                v[key]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect::<Vec<_>>()
            };
            let (files, tests, xtests) = (
                names("GoFiles"),
                names("TestGoFiles"),
                names("XTestGoFiles"),
            );
            let file = files
                .first()
                .or(tests.first())
                .or(xtests.first())
                .map(|f| dir.join(f));
            let package = Package {
                import_path: s(&v["ImportPath"]),
                name: s(&v["Name"]),
                file,
                tests: !tests.is_empty() || !xtests.is_empty(),
                error: v["Error"]["Err"].as_str().map(str::to_string),
                dir,
            };
            (v["Module"]["Dir"].as_str().map(PathBuf::from), package)
        })
        .collect()
}

/// Each package into its module: the one `go list` named, else the one
/// whose folder holds it (deepest first). Packages sorted by path.
pub(crate) fn assign(modules: &mut [Module], packages: Vec<(Option<PathBuf>, Package)>) {
    for (module_dir, p) in packages {
        let named = module_dir
            .as_ref()
            .and_then(|d| modules.iter().position(|m| m.dir == *d));
        let holder = named.or_else(|| {
            modules
                .iter()
                .enumerate()
                .filter(|(_, m)| p.dir.starts_with(&m.dir))
                .max_by_key(|(_, m)| m.dir.components().count())
                .map(|(i, _)| i)
        });
        if let Some(i) = holder {
            modules[i].packages.push(p);
        }
    }
    for m in modules {
        m.packages.sort_by(|a, b| a.import_path.cmp(&b.import_path));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Job {
    Sync,
    Tidy,
    Download,
}

impl Job {
    fn action(self) -> Action {
        match self {
            Job::Sync => SYNC,
            Job::Tidy => TIDY,
            Job::Download => DOWNLOAD,
        }
    }

    /// The `go mod` command it runs in each module first, if any.
    fn command(self) -> Option<&'static str> {
        match self {
            Job::Sync => None,
            Job::Tidy => Some("tidy"),
            Job::Download => Some("download"),
        }
    }
}

/// What a sync found: the modules, and the `go.mod`s and `go.work` read
/// (by their canonical paths), to tell a real change from a touch.
struct Synced {
    modules: Vec<Module>,
    manifests: HashMap<PathBuf, String>,
}

enum SyncMsg {
    Event(BuildEvent),
    Done(Result<Synced, String>),
}

/// The go tool: on PATH (or Homebrew's), else where Go's installer puts it.
fn go() -> PathBuf {
    oxide_workbench::agents::find_program("go")
        .or_else(|| Some(PathBuf::from("/usr/local/go/bin/go")).filter(|p| p.is_file()))
        .unwrap_or_else(|| "go".into())
}

struct GoSync {
    sync_on_change: bool,
    root: PathBuf,
    view: Rc<window::View>,
    rx: Option<Receiver<SyncMsg>>,
    /// What's under way (for progress, and to ignore the `go.mod` a tidy
    /// writes).
    job: Job,
    events: Vec<BuildEvent>,
    cancel: Arc<AtomicBool>,
    /// The last sync's `go.mod`s and `go.work`.
    manifests: HashMap<PathBuf, String>,
}

impl GoSync {
    fn new(root: PathBuf, view: Rc<window::View>) -> Self {
        Self {
            sync_on_change: true,
            root,
            view,
            rx: None,
            job: Job::Sync,
            events: Vec::new(),
            cancel: Default::default(),
            manifests: HashMap::new(),
        }
    }

    /// Run `job` on a worker: the Go version, the modules (and their `go
    /// mod` command first, for Tidy and Download), then the packages, each
    /// step in the Build window.
    fn spawn(&mut self, job: Job, waker: Waker) {
        // One at a time: what's under way stops for the new one.
        self.cancel.store(true, Ordering::Relaxed);
        let cancel: Arc<AtomicBool> = Default::default();
        self.cancel = cancel.clone();
        self.job = job;
        let (tx, rx) = channel();
        let root = self.root.clone();
        let name = root
            .file_name()
            .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
        std::thread::Builder::new()
            .name("go-sync".into())
            .spawn(move || {
                let send = |e: BuildEvent| {
                    let _ = tx.send(SyncMsg::Event(e));
                    waker.wake();
                };
                send(BuildEvent::Started {
                    view: "Sync".into(),
                    title: match job.command() {
                        None => format!("Sync {name}"),
                        Some(c) => format!("go mod {c}: {name}"),
                    },
                    rerun: Some(job.action()),
                    stop: Some(SYNC_STOP),
                });
                let go = go();
                let mut id = 0;
                let mut step = |title: &str, args: &[&str], cwd: &Path| {
                    id += 1;
                    send(BuildEvent::Step {
                        id,
                        title: title.into(),
                    });
                    let rel = cwd.strip_prefix(&root).unwrap_or(cwd);
                    send(BuildEvent::Output {
                        text: if rel.as_os_str().is_empty() {
                            format!("go {}\n", args.join(" "))
                        } else {
                            format!("cd {} && go {}\n", rel.display(), args.join(" "))
                        },
                        kind: OutputKind::Command,
                    });
                    let t = Instant::now();
                    let out = run_cancellable(
                        std::process::Command::new(&go).args(args).current_dir(cwd),
                        &cancel,
                    );
                    let ok = matches!(&out, Ok(o) if o.status.success());
                    match &out {
                        Ok(o) if !o.stderr.is_empty() => send(BuildEvent::Output {
                            text: String::from_utf8_lossy(&o.stderr).into_owned(),
                            kind: OutputKind::Err,
                        }),
                        Ok(_) => {}
                        Err(e) => send(BuildEvent::Output {
                            text: format!("can't run go: {e}\n"),
                            kind: OutputKind::Err,
                        }),
                    }
                    send(BuildEvent::StepDone {
                        id,
                        ok,
                        ms: t.elapsed().as_secs_f32() * 1000.0,
                    });
                    out.ok().filter(|_| ok)
                };
                let result = (|| {
                    let version =
                        step("Getting Go version", &["version"], &root).ok_or("can't run go")?;
                    send(BuildEvent::Output {
                        text: String::from_utf8_lossy(&version.stdout).into_owned(),
                        kind: OutputKind::Out,
                    });
                    let mut manifests = HashMap::new();
                    let mut keep = |path: PathBuf| {
                        if let Ok(text) = std::fs::read_to_string(&path) {
                            manifests.insert(path.canonicalize().unwrap_or(path), text);
                        }
                    };
                    // A workspace's modules, else the folder's own.
                    let dirs: Vec<PathBuf> = if root.join("go.work").is_file() {
                        let o = step("Reading go.work", &["work", "edit", "-json"], &root)
                            .ok_or("go.work couldn't be read")?;
                        keep(root.join("go.work"));
                        parse_work(&String::from_utf8_lossy(&o.stdout))?
                            .into_iter()
                            .map(|p| root.join(p))
                            .collect()
                    } else {
                        vec![root.clone()]
                    };
                    // A module's folder in step titles: `app/`, or none for
                    // the project's own.
                    let within = |d: &Path| match d.strip_prefix(&root) {
                        Ok(rel) if !rel.as_os_str().is_empty() => format!("{}/", rel.display()),
                        _ => String::new(),
                    };
                    let mut failed = None;
                    if let Some(command) = job.command() {
                        for d in &dirs {
                            let title = match within(d) {
                                w if w.is_empty() => format!("go mod {command}"),
                                w => format!("go mod {command} in {}", w.trim_end_matches('/')),
                            };
                            if step(&title, &["mod", command], d).is_none() {
                                failed = Some(format!("go mod {command} failed"));
                            }
                            if cancel.load(Ordering::Relaxed) {
                                return Err("stopped".to_string());
                            }
                        }
                    }
                    let mut modules = Vec::new();
                    for d in &dirs {
                        let o = step(
                            &format!("Reading {}go.mod", within(d)),
                            &["mod", "edit", "-json"],
                            d,
                        )
                        .ok_or_else(|| {
                            format!("{} couldn't be read", d.join("go.mod").display())
                        })?;
                        keep(d.join("go.mod"));
                        modules.push(parse_mod(&String::from_utf8_lossy(&o.stdout), d)?);
                    }
                    // `-find`: the packages without resolving their
                    // imports; `-e`: broken ones too. Each
                    // module's own pattern: a workspace's folder matches
                    // none of them as `./...`.
                    let patterns: Vec<String> = dirs
                        .iter()
                        .map(|d| match d.strip_prefix(&root) {
                            Ok(rel) if !rel.as_os_str().is_empty() => {
                                format!("./{}/...", rel.display())
                            }
                            _ => "./...".to_string(),
                        })
                        .collect();
                    let mut args = vec![
                        "list",
                        "-find",
                        "-e",
                        "-json=ImportPath,Name,Dir,Module,GoFiles,TestGoFiles,XTestGoFiles,Error",
                    ];
                    args.extend(patterns.iter().map(String::as_str));
                    let list = step("Listing packages", &args, &root);
                    if let Some(o) = list {
                        assign(
                            &mut modules,
                            parse_packages(&String::from_utf8_lossy(&o.stdout)),
                        );
                    }
                    if cancel.load(Ordering::Relaxed) {
                        return Err("stopped".to_string());
                    }
                    let count = |n: usize, what: &str| {
                        format!("{n} {what}{}", if n == 1 { "" } else { "s" })
                    };
                    send(BuildEvent::Output {
                        text: format!(
                            "{}, {}\n",
                            count(modules.len(), "module"),
                            count(modules.iter().map(|m| m.packages.len()).sum(), "package")
                        ),
                        kind: OutputKind::Out,
                    });
                    Ok((Synced { modules, manifests }, failed))
                })();
                let (result, failed) = match result {
                    Ok((s, failed)) => (Ok(s), failed),
                    Err(e) => (Err(e.to_string()), None),
                };
                send(BuildEvent::Finished {
                    ok: result.is_ok() && failed.is_none(),
                    message: result.as_ref().err().cloned().or(failed),
                });
                let _ = tx.send(SyncMsg::Done(result));
                waker.wake();
            })
            .expect("spawn go-sync");
        self.rx = Some(rx);
    }

    /// Whether `paths` change a module's `go.mod` or the `go.work` from what
    /// the last sync read (a save that changes nothing doesn't count).
    fn manifests_changed(&self, paths: &[PathBuf]) -> bool {
        paths.iter().any(|p| {
            let named = p
                .file_name()
                .is_some_and(|n| n == "go.mod" || n == "go.work");
            if !named || !p.starts_with(&self.root) && !self.manifests.contains_key(p) {
                return false;
            }
            let key = p.canonicalize().unwrap_or_else(|_| p.clone());
            std::fs::read_to_string(p).ok() != self.manifests.get(&key).cloned()
        })
    }
}

impl BackgroundTask for GoSync {
    fn start(&mut self, waker: Waker) {
        self.spawn(Job::Sync, waker);
    }

    /// The job's events into `events`; the modules, once synced, into the
    /// window. Nothing for the status bar: it reports in the Build window.
    fn poll(&mut self, tree: &mut WidgetTree) -> Option<String> {
        let mut result = None;
        while let Some(msg) = self.rx.as_ref().and_then(|rx| rx.try_recv().ok()) {
            match msg {
                SyncMsg::Event(e) => self.events.push(e),
                SyncMsg::Done(r) => {
                    result = Some(r);
                    self.rx = None;
                }
            }
        }
        if let Some(r) = result {
            let r = r.map(|s| {
                self.manifests = s.manifests;
                s.modules
            });
            *self.view.modules.borrow_mut() = Some(r);
            self.view.dirty.set(true);
        }
        window::sync(tree, &self.view);
        None
    }

    fn take_opens(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.view.opens.borrow_mut())
    }

    fn build_events(&mut self) -> Vec<BuildEvent> {
        std::mem::take(&mut self.events)
    }

    fn progress(&self) -> Option<TaskProgress> {
        self.rx.is_some().then(|| TaskProgress {
            title: match self.job.command() {
                None => "Syncing Go modules".into(),
                Some(c) => format!("Running go mod {c}"),
            },
            detail: None,
            fraction: None,
        })
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.sync_on_change = settings.bool("go.sync_on_change");
    }

    /// A `go.mod` or `go.work` changed: sync again. Not while a tidy or
    /// download runs (it writes them, and syncs after); not on `go.sum`.
    fn files_changed(&mut self, paths: &[PathBuf], waker: &Waker) {
        let writing = self.rx.is_some() && self.job != Job::Sync;
        if self.sync_on_change && !writing && self.manifests_changed(paths) {
            self.spawn(Job::Sync, waker.clone());
        }
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        for job in [Job::Sync, Job::Tidy, Job::Download] {
            if *action == job.action() {
                self.spawn(job, waker.clone());
                return true;
            }
        }
        if *action == SYNC_STOP {
            self.cancel.store(true, Ordering::Relaxed);
            return self.rx.is_some();
        }
        false
    }
}

#[cfg(test)]
mod tests;
