//! The .NET profile (D-070, ADR 0006, D-459): solutions and projects, as
//! Rider has them. The language itself (grammar, Roslyn's server,
//! runnables, netcoredbg) is `oxide-lang-csharp`; this detects a solution
//! or project and adds:
//! - a **.NET** tool window on the right: the solution's projects (what
//!   each is: a program, library or tests, and its framework), each
//!   project's NuGet packages (versions, central ones too) and project
//!   references;
//! - **sync**: the solution's projects (`dotnet sln list`, else the
//!   `.csproj` files found), then each one evaluated by MSBuild
//!   (`dotnet msbuild -getProperty … -getItem …`: properties and items as
//!   MSBuild sees them, `Directory.Build.props` and central package
//!   versions included, nothing built), on a worker, on start, when a
//!   project file changes and on demand, its steps in the Build window's
//!   Sync tab;
//! - **Restore** (`dotnet restore`), then a sync;
//! - `bin` and `obj` excluded, and icons for solutions and project files.

mod window;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use crate::{files_with, projects_under};
use oxide_ui::Waker;
use oxide_ui::kit::{Action, WidgetTree};
use oxide_workbench::language::FileIcon;
use oxide_workbench::profile::{
    BackgroundTask, BuildEvent, Contributions, LanguageProfile, OutputKind, TaskProgress,
    run_cancellable,
};
use oxide_workbench::settings::{SettingDef, Settings};
use oxide_workbench::{Anchor, ToolWindow};
use serde_json::Value;

/// Read the solution and its projects again.
pub const SYNC: Action = Action::new("dotnet.sync");
/// Stop the sync (or restore) under way.
pub const SYNC_STOP: Action = Action::new("dotnet.syncStop");
/// `dotnet restore`, then a sync.
pub const RESTORE: Action = Action::new("dotnet.restore");

const PAGE: &str = "Languages & Frameworks/C#/.NET";

/// A bundled icon (our own SVGs: parsing can't fail at run time).
fn icon(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct DotnetProfile;

impl LanguageProfile for DotnetProfile {
    fn docs(&self) -> Vec<oxide_workbench::docs::DocPage> {
        vec![
            oxide_workbench::docs::page(
                "profile-dotnet",
                include_str!("../../../docs/profile-dotnet.md"),
            )
            .with_screenshots(crate::doc_shots::SCREENSHOTS),
        ]
    }

    fn id(&self) -> &'static str {
        "dotnet"
    }

    fn name(&self) -> &'static str {
        ".NET"
    }

    /// A solution or project in the folder.
    fn detect(&self, root: &Path) -> bool {
        !files_with(root, &["sln", "slnx", "csproj"]).is_empty()
    }

    /// A file opens its solution's folder, else its project's (the folder
    /// Roslyn's server loads).
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        crate::dotnet_root(file).filter(|r| self.detect(r))
    }

    fn activate(&self, root: &Path) -> Contributions {
        let view: Rc<window::View> = Rc::default();
        *view.root_name.borrow_mut() = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let shown = view.clone();
        Contributions {
            // Build files (D-703): an agent's write of one makes the next
            // check on saving ask first. MSBuild's project files and the files they import.
            build_files: vec![
                "*.csproj",
                "*.fsproj",
                "*.vbproj",
                "*.props",
                "*.targets",
                "global.json",
                "nuget.config",
                "NuGet.Config",
            ],
            // Build output and intermediate files.
            excluded_dirs: vec!["bin", "obj"],
            settings: vec![SettingDef::bool(
                "dotnet.sync_on_change",
                "Sync when a project file changes",
                PAGE,
                true,
            )],
            file_icons: vec![
                FileIcon {
                    names: vec![],
                    extensions: vec!["sln", "slnx"],
                    icon: icon(include_bytes!("../../../icons/solution.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["csproj", "props", "targets"],
                    icon: icon(include_bytes!("../../../icons/project.svg")),
                },
            ],
            tool_windows: vec![ToolWindow {
                controls: oxide_workbench::Controls {
                    custom: vec![
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::refresh().clone(),
                            title: "Sync .NET Projects".into(),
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
                id: "dotnet".into(),
                title: ".NET".into(),
                anchor: Anchor::Right,
                icon: Some(icon(include_bytes!("../../../icons/dotnetToolWindow.svg"))),
                stripe_label: ".N".into(),
                keys: None,
                open: false,
                title_accessory: None,
                title_widget: None,
                content: Box::new(move |tree: &mut WidgetTree, _| {
                    window::content(tree, shown.clone())
                }),
            }],
            actions: vec![
                (SYNC, "Sync .NET Projects".into(), None),
                (RESTORE, "Restore NuGet Packages".into(), None),
            ],
            tasks: vec![Box::new(DotnetSync::new(root.to_path_buf(), view))],
            ..Default::default()
        }
    }
}

/// A project, as MSBuild evaluates it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Project {
    pub name: String,
    /// Its `.csproj`.
    pub path: PathBuf,
    /// `net11.0`, or the frameworks it targets (`net8.0;net10.0`).
    pub frameworks: String,
    /// `program`, `library` or `tests`.
    pub kind: &'static str,
    pub packages: Vec<Package>,
    /// The projects it references (their `.csproj`s).
    pub references: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Package {
    pub name: String,
    /// Its version: its own, else the central one (`Directory.Packages.props`).
    pub version: String,
}

/// A project from `dotnet msbuild -getProperty … -getItem …`'s JSON.
pub(crate) fn parse_project(json: &str, path: &Path) -> Result<Project, String> {
    let v: Value =
        serde_json::from_str(json).map_err(|e| format!("MSBuild's answer as JSON: {e}"))?;
    let prop = |k: &str| v["Properties"][k].as_str().unwrap_or("").trim().to_string();
    let items = |k: &str| v["Items"][k].as_array().cloned().unwrap_or_default();
    let central: HashMap<String, String> = items("PackageVersion")
        .iter()
        .filter_map(|i| {
            Some((
                i["Identity"].as_str()?.to_lowercase(),
                i["Version"].as_str()?.to_string(),
            ))
        })
        .collect();
    let mut packages: Vec<Package> = items("PackageReference")
        .iter()
        .filter_map(|i| {
            let name = i["Identity"].as_str()?.to_string();
            let own = i["Version"].as_str().unwrap_or("");
            let version = if own.is_empty() {
                i["VersionOverride"]
                    .as_str()
                    .filter(|o| !o.is_empty())
                    .map(str::to_string)
                    .or_else(|| central.get(&name.to_lowercase()).cloned())
                    .unwrap_or_default()
            } else {
                own.to_string()
            };
            Some(Package { name, version })
        })
        .collect();
    packages.sort_by_key(|p| p.name.to_lowercase());
    let dir = path.parent().unwrap_or(Path::new(""));
    let references = items("ProjectReference")
        .iter()
        .filter_map(|i| {
            // `FullPath` when MSBuild gives it; else the include, relative
            // to the project, with Windows' separators.
            let full = i["FullPath"].as_str().map(PathBuf::from);
            full.or_else(|| {
                i["Identity"]
                    .as_str()
                    .map(|r| dir.join(r.replace('\\', "/")))
            })
        })
        .collect();
    let frameworks = match prop("TargetFramework") {
        f if f.is_empty() => prop("TargetFrameworks"),
        f => f,
    };
    let output = prop("OutputType").to_lowercase();
    let kind = if prop("IsTestProject").eq_ignore_ascii_case("true") {
        "tests"
    } else if output == "exe" || output == "winexe" {
        "program"
    } else {
        "library"
    };
    let name = match prop("AssemblyName") {
        n if n.is_empty() => path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned()),
        n => n,
    };
    Ok(Project {
        name,
        path: path.to_path_buf(),
        frameworks,
        kind,
        packages,
        references,
    })
}

/// A solution's projects from `dotnet sln list` (paths after the dashes,
/// relative to the solution).
pub(crate) fn parse_sln_list(text: &str, root: &Path) -> Vec<PathBuf> {
    text.lines()
        .skip_while(|l| !l.starts_with("---"))
        .skip(1)
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| root.join(l.replace('\\', "/")))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Job {
    Sync,
    Restore,
}

impl Job {
    fn action(self) -> Action {
        match self {
            Job::Sync => SYNC,
            Job::Restore => RESTORE,
        }
    }
}

enum SyncMsg {
    Event(BuildEvent),
    Done(Result<(Vec<Project>, HashMap<PathBuf, String>), String>),
}

/// Whether a changed file is one the sync reads: a project, a solution,
/// or MSBuild's shared files (`Directory.Build.props`,
/// `Directory.Packages.props`, `.targets`).
fn is_project_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e, "csproj" | "sln" | "slnx" | "props" | "targets"))
}

struct DotnetSync {
    sync_on_change: bool,
    root: PathBuf,
    view: Rc<window::View>,
    rx: Option<Receiver<SyncMsg>>,
    job: Job,
    events: Vec<BuildEvent>,
    cancel: Arc<AtomicBool>,
    /// The project files the last sync read, by their canonical paths.
    read: HashMap<PathBuf, String>,
}

impl DotnetSync {
    fn new(root: PathBuf, view: Rc<window::View>) -> Self {
        Self {
            sync_on_change: true,
            root,
            view,
            rx: None,
            job: Job::Sync,
            events: Vec::new(),
            cancel: Default::default(),
            read: HashMap::new(),
        }
    }

    fn spawn(&mut self, job: Job, waker: Waker) {
        self.cancel.store(true, Ordering::Relaxed);
        let cancel: Arc<AtomicBool> = Default::default();
        self.cancel = cancel.clone();
        self.job = job;
        let (tx, rx) = channel();
        let root = self.root.clone();
        let name = root
            .file_name()
            .map_or_else(|| "solution".into(), |n| n.to_string_lossy().into_owned());
        std::thread::Builder::new()
            .name("dotnet-sync".into())
            .spawn(move || {
                let send = |e: BuildEvent| {
                    let _ = tx.send(SyncMsg::Event(e));
                    waker.wake();
                };
                send(BuildEvent::Started {
                    view: "Sync".into(),
                    title: match job {
                        Job::Sync => format!("Sync {name}"),
                        Job::Restore => format!("dotnet restore: {name}"),
                    },
                    rerun: Some(job.action()),
                    stop: Some(SYNC_STOP),
                });
                let dotnet = crate::dotnet();
                let mut id = 0;
                let mut step = |title: &str, args: &[&str]| {
                    id += 1;
                    send(BuildEvent::Step {
                        id,
                        title: title.into(),
                    });
                    send(BuildEvent::Output {
                        text: format!("dotnet {}\n", args.join(" ")),
                        kind: OutputKind::Command,
                    });
                    let t = Instant::now();
                    let out = run_cancellable(
                        std::process::Command::new(&dotnet)
                            .args(args)
                            .current_dir(&root)
                            // No first-run banner or telemetry notice.
                            .env("DOTNET_NOLOGO", "1")
                            .env("DOTNET_SKIP_FIRST_TIME_EXPERIENCE", "1"),
                        &cancel,
                    );
                    let ok = matches!(&out, Ok(o) if o.status.success());
                    match &out {
                        // MSBuild says what's wrong on standard output.
                        Ok(o) if !ok => send(BuildEvent::Output {
                            text: format!(
                                "{}{}",
                                String::from_utf8_lossy(&o.stdout),
                                String::from_utf8_lossy(&o.stderr)
                            ),
                            kind: OutputKind::Err,
                        }),
                        Ok(o) if !o.stderr.is_empty() => send(BuildEvent::Output {
                            text: String::from_utf8_lossy(&o.stderr).into_owned(),
                            kind: OutputKind::Err,
                        }),
                        Ok(_) => {}
                        Err(e) => send(BuildEvent::Output {
                            text: format!("can't run dotnet: {e}\n"),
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
                let stopped = || cancel.load(Ordering::Relaxed);
                let result = (|| {
                    let version = step("Getting the .NET SDK's version", &["--version"])
                        .ok_or("can't run dotnet")?;
                    send(BuildEvent::Output {
                        text: format!(".NET SDK {}", String::from_utf8_lossy(&version.stdout)),
                        kind: OutputKind::Out,
                    });
                    let mut failed = None;
                    if job == Job::Restore && step("Restoring packages", &["restore"]).is_none() {
                        failed = Some("dotnet restore failed".to_string());
                    }
                    if stopped() {
                        return Err("stopped".to_string());
                    }
                    let mut read = HashMap::new();
                    let mut keep = |p: &Path| {
                        if let Ok(text) = std::fs::read_to_string(p) {
                            read.insert(p.canonicalize().unwrap_or(p.to_path_buf()), text);
                        }
                    };
                    // The solution's projects, else those in the folder.
                    let solution = files_with(&root, &["slnx", "sln"]).into_iter().next();
                    let projects = match &solution {
                        Some(sln) => {
                            keep(sln);
                            let file = sln
                                .file_name()
                                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                            let o = step(&format!("Reading {file}"), &["sln", &file, "list"])
                                .ok_or_else(|| format!("{file} couldn't be read"))?;
                            parse_sln_list(&String::from_utf8_lossy(&o.stdout), &root)
                        }
                        None => projects_under(&root),
                    };
                    let mut out = Vec::new();
                    for p in projects {
                        if stopped() {
                            return Err("stopped".to_string());
                        }
                        keep(&p);
                        let rel = p
                            .strip_prefix(&root)
                            .unwrap_or(&p)
                            .to_string_lossy()
                            .into_owned();
                        let shown = p
                            .file_stem()
                            .map_or_else(|| rel.clone(), |s| s.to_string_lossy().into_owned());
                        let o = step(
                            &format!("Reading {shown}"),
                            &[
                                "msbuild",
                                &rel,
                                "-getProperty:TargetFramework",
                                "-getProperty:TargetFrameworks",
                                "-getProperty:OutputType",
                                "-getProperty:IsTestProject",
                                "-getProperty:AssemblyName",
                                "-getItem:PackageReference",
                                "-getItem:PackageVersion",
                                "-getItem:ProjectReference",
                            ],
                        );
                        match o {
                            Some(o) => {
                                out.push(parse_project(&String::from_utf8_lossy(&o.stdout), &p)?)
                            }
                            None => failed = Some(format!("{shown} couldn't be read")),
                        }
                    }
                    for shared in [
                        "Directory.Build.props",
                        "Directory.Packages.props",
                        "Directory.Build.targets",
                    ] {
                        keep(&root.join(shared));
                    }
                    let count = |n: usize, what: &str| {
                        format!("{n} {what}{}", if n == 1 { "" } else { "s" })
                    };
                    send(BuildEvent::Output {
                        text: format!(
                            "{}, {}\n",
                            count(out.len(), "project"),
                            count(
                                out.iter().map(|p| p.packages.len()).sum(),
                                "package reference"
                            )
                        ),
                        kind: OutputKind::Out,
                    });
                    Ok(((out, read), failed))
                })();
                let (result, failed) = match result {
                    Ok((r, failed)) => (Ok(r), failed),
                    Err(e) => (Err(e), None),
                };
                send(BuildEvent::Finished {
                    ok: result.is_ok() && failed.is_none(),
                    message: result.as_ref().err().cloned().or(failed),
                });
                let _ = tx.send(SyncMsg::Done(result));
                waker.wake();
            })
            .expect("spawn dotnet-sync");
        self.rx = Some(rx);
    }

    /// Whether `paths` change a project file from what the last sync read
    /// (a new one counts; a save that changes nothing doesn't).
    fn projects_changed(&self, paths: &[PathBuf]) -> bool {
        paths.iter().any(|p| {
            if !is_project_file(p) || !p.starts_with(&self.root) {
                return false;
            }
            // Build output's own `.props` (NuGet's, in `obj`) don't count.
            if p.components()
                .any(|c| matches!(c.as_os_str().to_str(), Some("obj" | "bin")))
            {
                return false;
            }
            let key = p.canonicalize().unwrap_or_else(|_| p.clone());
            std::fs::read_to_string(p).ok() != self.read.get(&key).cloned()
        })
    }
}

impl BackgroundTask for DotnetSync {
    fn start(&mut self, waker: Waker) {
        self.spawn(Job::Sync, waker);
    }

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
            let r = r.map(|(projects, read)| {
                self.read = read;
                projects
            });
            *self.view.projects.borrow_mut() = Some(r);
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
            title: match self.job {
                Job::Sync => "Syncing .NET projects".into(),
                Job::Restore => "Restoring NuGet packages".into(),
            },
            detail: None,
            fraction: None,
        })
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.sync_on_change = settings.bool("dotnet.sync_on_change");
    }

    /// A project file changed: sync again. Not while a restore runs (it
    /// writes `obj`'s, and syncs after).
    fn files_changed(&mut self, paths: &[PathBuf], waker: &Waker) {
        let restoring = self.rx.is_some() && self.job == Job::Restore;
        if self.sync_on_change && !restoring && self.projects_changed(paths) {
            self.spawn(Job::Sync, waker.clone());
        }
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        for job in [Job::Sync, Job::Restore] {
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
