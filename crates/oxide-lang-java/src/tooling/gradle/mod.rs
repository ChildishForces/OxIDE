//! The Gradle profile (D-070, ADR 0006, D-464): Gradle builds, as IntelliJ
//! has them. The languages (Java, Kotlin, Groovy; their servers and the
//! Gradle run configuration type) are their own crates; this detects a
//! Gradle build and adds:
//! - a **Gradle** tool window on the right: each project (its plugins and
//!   Java toolchain), its tasks by group (double-click one to run it), its
//!   declared dependencies and its source sets' folders;
//! - **sync**: OxIDE's init script (`gradle/oxide-model.gradle`) run by the
//!   build's own wrapper (`help`, no configuration cache), printing the
//!   model on one line once every project is configured; nothing is
//!   resolved or built. On start, on demand, and when a build script,
//!   `gradle.properties`, a version catalog or the wrapper's properties
//!   change from what the last sync read; its step in the Build window's
//!   Sync tab;
//! - `build`, `.gradle` and `.kotlin` excluded.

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
    BackgroundTask, BuildEvent, Contributions, LanguageProfile, OutputKind, RunRequest,
    TaskProgress, run_cancellable,
};
use oxide_workbench::settings::{SettingDef, Settings};
use oxide_workbench::{Anchor, ToolWindow};
use serde_json::Value;

/// IntelliJ's "Sync All Gradle Projects".
pub const SYNC: Action = Action::new("gradle.sync");
pub const SYNC_STOP: Action = Action::new("gradle.syncStop");

const PAGE: &str = "Languages & Frameworks/Java/Gradle";
const MODEL_SCRIPT: &str = include_str!("gradle/oxide-model.gradle");
const SETTINGS_FILES: &[&str] = &["settings.gradle.kts", "settings.gradle"];
const BUILD_FILES: &[&str] = &["build.gradle.kts", "build.gradle"];

fn icon(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct GradleProfile;

impl LanguageProfile for GradleProfile {
    fn docs(&self) -> Vec<oxide_workbench::docs::DocPage> {
        vec![
            oxide_workbench::docs::page(
                "profile-gradle",
                include_str!("../../../docs/profile-gradle.md"),
            )
            .with_screenshots(crate::doc_shots::SCREENSHOTS),
        ]
    }

    fn id(&self) -> &'static str {
        "gradle"
    }

    fn name(&self) -> &'static str {
        "Gradle"
    }

    fn detect(&self, root: &Path) -> bool {
        SETTINGS_FILES
            .iter()
            .chain(BUILD_FILES)
            .any(|f| root.join(f).is_file())
    }

    /// A file opens its build (its settings' folder).
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        crate::run::gradle_root(file)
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
            // check on saving ask first. Gradle's scripts, settings and wrapper.
            build_files: vec![
                "build.gradle",
                "build.gradle.kts",
                "settings.gradle",
                "settings.gradle.kts",
                "gradle.properties",
                "gradle/wrapper/gradle-wrapper.properties",
                "*.gradle",
                "*.gradle.kts",
            ],
            excluded_dirs: vec!["build", ".gradle", ".kotlin"],
            settings: vec![SettingDef::bool(
                "gradle.sync_on_change",
                "Sync when build scripts change",
                PAGE,
                true,
            )],
            tool_windows: vec![ToolWindow {
                controls: oxide_workbench::Controls {
                    custom: vec![
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::refresh().clone(),
                            title: "Sync All Gradle Projects".into(),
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
                id: "gradle".into(),
                title: "Gradle".into(),
                anchor: Anchor::Right,
                icon: Some(icon(include_bytes!("../../../icons/gradleToolWindow.svg"))),
                stripe_label: "Gr".into(),
                keys: None,
                open: false,
                title_accessory: None,
                title_widget: None,
                content: Box::new(move |tree: &mut WidgetTree, _| {
                    window::content(tree, shown.clone())
                }),
            }],
            actions: vec![(SYNC, "Sync All Gradle Projects".into(), None)],
            tasks: vec![Box::new(GradleSync::new(root.to_path_buf(), view))],
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct GradleProject {
    /// `:`, `:app`, `:libs:core`.
    pub path: String,
    pub name: String,
    pub dir: PathBuf,
    /// Its build script, if it has one.
    pub build_file: Option<PathBuf>,
    /// Among the plugins OxIDE knows (`java`, `application`, Kotlin's…).
    pub plugins: Vec<String>,
    pub toolchain: Option<u32>,
    pub main_class: Option<String>,
    pub source_sets: Vec<SourceSet>,
    pub dependencies: Vec<Dependency>,
    pub tasks: Vec<Task>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct SourceSet {
    pub name: String,
    /// Java, Kotlin and resource folders.
    pub dirs: Vec<PathBuf>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Dependency {
    pub configuration: String,
    pub group: Option<String>,
    pub name: String,
    pub version: Option<String>,
    /// A project dependency's path.
    pub project: Option<String>,
}

impl Dependency {
    /// `com.google.guava:guava:33.5.0-jre`, or a project's path.
    pub fn label(&self) -> String {
        if let Some(p) = &self.project {
            return format!("project {p}");
        }
        let mut s = match &self.group {
            Some(g) => format!("{g}:{}", self.name),
            None => self.name.clone(),
        };
        if let Some(v) = &self.version {
            s.push(':');
            s.push_str(v);
        }
        s
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Task {
    pub name: String,
    pub group: Option<String>,
}

/// The model from the init script's output (the `##oxide-model` line).
pub(crate) fn parse_model(output: &str) -> Result<Vec<GradleProject>, String> {
    let json = output
        .lines()
        .find_map(|l| l.trim().strip_prefix("##oxide-model "))
        .ok_or("the build printed no model")?;
    let v: Value = serde_json::from_str(json).map_err(|e| format!("the model as JSON: {e}"))?;
    let s = |v: &Value| v.as_str().map(str::to_string);
    let paths = |v: &Value| -> Vec<PathBuf> {
        v.as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| p.as_str())
            .map(PathBuf::from)
            .collect()
    };
    let mut projects: Vec<GradleProject> = v["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            let dir = PathBuf::from(s(&p["dir"]).unwrap_or_default());
            let build_file = BUILD_FILES
                .iter()
                .map(|f| dir.join(f))
                .find(|f| f.is_file());
            let mut tasks: Vec<Task> = p["tasks"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|t| Task {
                    name: s(&t["name"]).unwrap_or_default(),
                    group: s(&t["group"]),
                })
                .collect();
            tasks.sort_by(|a, b| a.name.cmp(&b.name));
            GradleProject {
                path: s(&p["path"]).unwrap_or_default(),
                name: s(&p["name"]).unwrap_or_default(),
                build_file,
                plugins: p["plugins"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect(),
                toolchain: p["toolchain"].as_u64().map(|v| v as u32),
                main_class: s(&p["mainClass"]),
                source_sets: p["sourceSets"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|ss| {
                        let mut dirs = paths(&ss["java"]);
                        dirs.extend(paths(&ss["kotlin"]));
                        dirs.extend(paths(&ss["resources"]));
                        dirs.dedup();
                        SourceSet {
                            name: s(&ss["name"]).unwrap_or_default(),
                            dirs,
                        }
                    })
                    .collect(),
                dependencies: p["dependencies"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|d| Dependency {
                        configuration: s(&d["configuration"]).unwrap_or_default(),
                        group: s(&d["group"]),
                        name: s(&d["name"]).unwrap_or_default(),
                        version: s(&d["version"]),
                        project: s(&d["project"]),
                    })
                    .collect(),
                tasks,
                dir,
            }
        })
        .collect();
    // The root, then the others by path.
    projects.sort_by(|a, b| {
        (a.path != ":")
            .cmp(&(b.path != ":"))
            .then(a.path.cmp(&b.path))
    });
    Ok(projects)
}

/// Whether a changed file is one a sync reads.
fn is_build_file(path: &Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.ends_with(".gradle")
        || name.ends_with(".gradle.kts")
        || name == "gradle.properties"
        || name.ends_with(".versions.toml")
        || name == "gradle-wrapper.properties"
}

enum SyncMsg {
    Event(BuildEvent),
    Done(Result<(Vec<GradleProject>, HashMap<PathBuf, String>), String>),
}

struct GradleSync {
    sync_on_change: bool,
    root: PathBuf,
    view: Rc<window::View>,
    rx: Option<Receiver<SyncMsg>>,
    events: Vec<BuildEvent>,
    cancel: Arc<AtomicBool>,
    /// The build files the last sync read, by their canonical paths.
    read: HashMap<PathBuf, String>,
}

/// The build's files a sync reads: settings, build scripts (the root's and
/// each project's folder's), properties, catalogs, the wrapper's.
fn build_files(root: &Path, projects: &[GradleProject]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = SETTINGS_FILES
        .iter()
        .chain(BUILD_FILES)
        .map(|f| root.join(f))
        .chain([
            root.join("gradle.properties"),
            root.join("gradle/libs.versions.toml"),
            root.join("gradle/wrapper/gradle-wrapper.properties"),
        ])
        .collect();
    out.extend(projects.iter().filter_map(|p| p.build_file.clone()));
    out.retain(|p| p.is_file());
    out
}

impl GradleSync {
    fn new(root: PathBuf, view: Rc<window::View>) -> Self {
        Self {
            sync_on_change: true,
            root,
            view,
            rx: None,
            events: Vec::new(),
            cancel: Default::default(),
            read: HashMap::new(),
        }
    }

    fn spawn(&mut self, waker: Waker) {
        self.cancel.store(true, Ordering::Relaxed);
        let cancel: Arc<AtomicBool> = Default::default();
        self.cancel = cancel.clone();
        let (tx, rx) = channel();
        let root = self.root.clone();
        let name = root
            .file_name()
            .map_or_else(|| "build".into(), |n| n.to_string_lossy().into_owned());
        std::thread::Builder::new()
            .name("gradle-sync".into())
            .spawn(move || {
                let send = |e: BuildEvent| {
                    let _ = tx.send(SyncMsg::Event(e));
                    waker.wake();
                };
                send(BuildEvent::Started {
                    view: "Sync".into(),
                    title: format!("Sync {name}"),
                    rerun: Some(SYNC),
                    stop: Some(SYNC_STOP),
                });
                let result = (|| {
                    let script = std::env::temp_dir().join("oxide-gradle/oxide-model.gradle");
                    std::fs::create_dir_all(script.parent().unwrap_or(&root))
                        .map_err(|e| e.to_string())?;
                    if std::fs::read_to_string(&script).ok().as_deref() != Some(MODEL_SCRIPT) {
                        std::fs::write(&script, MODEL_SCRIPT).map_err(|e| e.to_string())?;
                    }
                    let wrapper = root.join(if cfg!(windows) {
                        "gradlew.bat"
                    } else {
                        "gradlew"
                    });
                    let program = if wrapper.is_file() {
                        wrapper.to_string_lossy().into_owned()
                    } else {
                        "gradle".to_string()
                    };
                    let args = [
                        "-q".to_string(),
                        "--console=plain".into(),
                        "--no-configuration-cache".into(),
                        "--init-script".into(),
                        script.to_string_lossy().into_owned(),
                        "-Doxide.model=true".into(),
                        "help".into(),
                    ];
                    send(BuildEvent::Step {
                        id: 1,
                        title: "Reading the build".into(),
                    });
                    let shown = if wrapper.is_file() {
                        "./gradlew"
                    } else {
                        "gradle"
                    };
                    send(BuildEvent::Output {
                        text: format!("{shown} {}\n", args.join(" ")),
                        kind: OutputKind::Command,
                    });
                    let t = Instant::now();
                    let out = run_cancellable(
                        std::process::Command::new(&program)
                            .args(&args)
                            .current_dir(&root),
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
                            text: format!("can't run {program}: {e}\n"),
                            kind: OutputKind::Err,
                        }),
                    }
                    send(BuildEvent::StepDone {
                        id: 1,
                        ok,
                        ms: t.elapsed().as_secs_f32() * 1000.0,
                    });
                    if cancel.load(Ordering::Relaxed) {
                        return Err("stopped".to_string());
                    }
                    let out = out.map_err(|e| e.to_string())?;
                    if !ok {
                        return Err("Gradle couldn't configure the build".into());
                    }
                    let projects = parse_model(&String::from_utf8_lossy(&out.stdout))?;
                    let tasks: usize = projects.iter().map(|p| p.tasks.len()).sum();
                    send(BuildEvent::Output {
                        text: format!("{} projects, {tasks} tasks\n", projects.len()),
                        kind: OutputKind::Out,
                    });
                    let read = build_files(&root, &projects)
                        .into_iter()
                        .filter_map(|p| {
                            let text = std::fs::read_to_string(&p).ok()?;
                            Some((p.canonicalize().unwrap_or(p), text))
                        })
                        .collect();
                    Ok((projects, read))
                })();
                send(BuildEvent::Finished {
                    ok: result.is_ok(),
                    message: result.as_ref().err().cloned(),
                });
                let _ = tx.send(SyncMsg::Done(result));
                waker.wake();
            })
            .expect("spawn gradle-sync");
        self.rx = Some(rx);
    }

    /// Whether `paths` change a build file from what the last sync read.
    fn build_changed(&self, paths: &[PathBuf]) -> bool {
        paths.iter().any(|p| {
            if !is_build_file(p) || !p.starts_with(&self.root) {
                return false;
            }
            if p.components()
                .any(|c| matches!(c.as_os_str().to_str(), Some("build" | ".gradle")))
            {
                return false;
            }
            let key = p.canonicalize().unwrap_or_else(|_| p.clone());
            std::fs::read_to_string(p).ok() != self.read.get(&key).cloned()
        })
    }
}

impl BackgroundTask for GradleSync {
    fn start(&mut self, waker: Waker) {
        self.spawn(waker);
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

    /// Tasks double-clicked in the window, run with the Gradle type.
    fn take_runs(&mut self) -> Vec<RunRequest> {
        std::mem::take(&mut *self.view.runs.borrow_mut())
            .into_iter()
            .map(|task| RunRequest {
                kind: "gradle".into(),
                name: task.clone(),
                values: oxide_workbench::run_configs::Values::from([
                    ("args".to_string(), task),
                    (
                        oxide_workbench::run_configs::CWD.to_string(),
                        self.root.to_string_lossy().into_owned(),
                    ),
                ]),
            })
            .collect()
    }

    fn build_events(&mut self) -> Vec<BuildEvent> {
        std::mem::take(&mut self.events)
    }

    fn progress(&self) -> Option<TaskProgress> {
        self.rx.is_some().then(|| TaskProgress {
            title: "Syncing Gradle projects".into(),
            detail: None,
            fraction: None,
        })
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.sync_on_change = settings.bool("gradle.sync_on_change");
    }

    fn files_changed(&mut self, paths: &[PathBuf], waker: &Waker) {
        if self.sync_on_change && self.build_changed(paths) {
            self.spawn(waker.clone());
        }
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        if *action == SYNC {
            self.spawn(waker.clone());
            return true;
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
