//! The Swift profile (D-070, ADR 0006, D-332): SwiftPM packages, as
//! IntelliJ shows a build tool's project. The language (grammar,
//! sourcekit-lsp, runnables, the Swift Package run configuration) is
//! `oxide-lang-swift`; this detects packages and adds:
//! - a **Swift Package** tool window (products, targets, dependencies) on
//!   the right;
//! - **sync**: `swift --version` and `swift package describe --type json`
//!   on a worker thread, on start, when `Package.swift` or
//!   `Package.resolved` changes, and on demand, its steps in the Build
//!   tool window's Sync tab; **Resolve** and **Update** run `swift package
//!   resolve` / `update` the same way;
//! - `Package.swift`'s and `Package.resolved`'s icons, and `.build` and
//!   `.swiftpm` excluded.
//!
//! The toolchain is the Swift language's choice (`tool_for`).

pub mod bsp;
mod preview;
mod window;
pub use oxide_lang_swift::xcode;
pub mod xcode_model;
mod xcode_view;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use oxide_ui::Waker;
use oxide_ui::kit::{Action, WidgetTree};
use oxide_workbench::language::FileIcon;
use oxide_workbench::profile::{
    BackgroundTask, BuildEvent, Contributions, LanguageProfile, OutputKind, TaskProgress,
};
use oxide_workbench::settings::{SettingDef, Settings};
use oxide_workbench::{Anchor, ToolWindow};

/// A bundled icon (our own SVGs: parsing can't fail at run time).
fn icon(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub const SYNC: Action = Action::new("swift.sync");
pub const SYNC_STOP: Action = Action::new("swift.syncStop");
pub const RESOLVE: Action = Action::new("swift.resolve");
pub const UPDATE: Action = Action::new("swift.update");
/// Write the Xcode project's `buildServer.json` (D-341), asked or not.
pub const SETUP_BUILD_SERVER: Action = Action::new("swift.setupBuildServer");

const PAGE: &str = "Languages & Frameworks/Swift/Swift Package Manager";

pub struct SwiftProfile;

impl LanguageProfile for SwiftProfile {
    fn id(&self) -> &'static str {
        "swift"
    }

    fn name(&self) -> &'static str {
        "Swift"
    }

    /// A package, or a folder holding an Xcode project (ADR 0016).
    fn detect(&self, root: &Path) -> bool {
        root.join("Package.swift").is_file() || !xcode::containers(root).is_empty()
    }

    /// An `.xcodeproj` or `.xcworkspace` opens its folder with it active.
    fn opens_as(&self, path: &Path) -> Option<oxide_workbench::profile::OpensAs> {
        let (root, name) = xcode::opens_as(path)?;
        Some(oxide_workbench::profile::OpensAs {
            root,
            settings: vec![(xcode::CONTAINER, serde_json::json!(name))],
        })
    }

    /// A file opens its (outermost) package.
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        let mut found = None;
        let mut dir = file.parent();
        while let Some(d) = dir {
            if d.join("Package.swift").is_file() {
                found = Some(d.to_path_buf());
            }
            dir = d.parent();
        }
        found.or_else(|| xcode::project_root(file))
    }

    fn activate(&self, root: &Path) -> Contributions {
        let view: Rc<window::View> = Rc::default();
        *view.root_name.borrow_mut() = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let shown = view.clone();
        // The Project tool window's Xcode view (D-337).
        let navigator: Rc<xcode_view::View> = Rc::default();
        let nav = navigator.clone();
        Contributions {
            // Xcode's bundles are one item each in the Project view (D-336).
            excluded_dirs: vec![".build", ".swiftpm", "*.xcodeproj", "*.xcworkspace"],
            folder_kinds: vec![folder_kind],
            settings: vec![
                SettingDef::choice_with(
                    xcode::CONTAINER,
                    "Xcode project",
                    "Languages & Frameworks/Swift/Xcode",
                    xcode::choices,
                    "auto",
                )
                .help("The workspace or project that builds, runs and gives code insight. Automatic: a workspace, else a project, the shallowest first.")
                .per_project(),
                SettingDef::bool(
                    "swiftpm.sync_on_change",
                    "Sync when Package.swift changes",
                    PAGE,
                    true,
                ),
            ],
            file_icons: vec![
                FileIcon {
                    names: vec!["Package.swift"],
                    extensions: vec![],
                    icon: icon(include_bytes!("../icons/swiftPackage.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["xcodeproj"],
                    icon: icon(include_bytes!("../icons/xcodeproj.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["xcworkspace"],
                    icon: icon(include_bytes!("../icons/xcworkspace.svg")),
                },
                FileIcon {
                    names: vec!["Package.resolved"],
                    extensions: vec![],
                    icon: icon(include_bytes!("../icons/packageResolved.svg")),
                },
            ],
            tool_windows: vec![ToolWindow {
                controls: oxide_workbench::Controls {
                    custom: vec![
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::refresh().clone(),
                            title: "Sync Swift Package".into(),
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
                id: "swiftpm".into(),
                title: "Swift Package".into(),
                anchor: Anchor::Right,
                icon: Some(icon(include_bytes!("../icons/swiftPackageToolWindow.svg"))),
                stripe_label: "Sw".into(),
                keys: None,
                open: false,
                title_accessory: None,
                content: Box::new(move |tree: &mut WidgetTree, _| {
                    window::content(tree, shown.clone())
                }),
            }],
            actions: vec![
                (SYNC, "Sync Swift Package".into(), None),
                (RESOLVE, "Resolve Package Dependencies".into(), None),
                (UPDATE, "Update Package Dependencies".into(), None),
                (SETUP_BUILD_SERVER, "Set Up Xcode Code Insight".into(), None),
            ],
            tasks: vec![Box::new(SwiftPmSync::new(
                root.to_path_buf(),
                view,
                navigator,
            ))],
            project_views: if xcode::containers(root).is_empty() {
                Vec::new()
            } else {
                vec![oxide_workbench::profile::ProjectView {
                    title: "Xcode".into(),
                    content: Box::new(move |tree: &mut WidgetTree, _| {
                        xcode_view::content(tree, nav.clone())
                    }),
                }]
            },
            // `#Preview`s, live beside the editor (D-334).
            live_previews: vec![preview::contribution(root.to_path_buf())],
            ..Default::default()
        }
    }
}

/// A package, from `swift package describe --type json`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Package {
    pub name: String,
    /// Its `Package.swift`.
    pub manifest: PathBuf,
    pub tools_version: String,
    /// `macOS 14.0`, `iOS 17.0`.
    pub platforms: Vec<String>,
    pub products: Vec<Product>,
    pub targets: Vec<Target>,
    pub deps: Vec<Dependency>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Product {
    pub name: String,
    /// `executable`, `library`, `plugin`, `macro`, `snippet`…
    pub kind: String,
    pub targets: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub name: String,
    /// `executable`, `library`, `test`, `macro`, `plugin`, `system`…
    pub kind: String,
    /// Its folder.
    pub path: PathBuf,
    /// Its first source file (what opens), if any.
    pub first_source: Option<PathBuf>,
}

/// A dependency as the manifest declares it, with what `Package.resolved`
/// pinned.
#[derive(Clone, Debug, PartialEq)]
pub struct Dependency {
    pub identity: String,
    /// Its URL, or its folder for a local package.
    pub location: String,
    /// The requirement (`1.0.0..<2.0.0`, `branch main`, `local`).
    pub requirement: String,
    /// The pinned version, else branch or short revision.
    pub pinned: Option<String>,
    /// A local package's folder.
    pub path: Option<PathBuf>,
}

/// Parse `swift package describe --type json`; targets and products as
/// the manifest lists them, targets sorted by kind then name.
pub fn parse_describe(json: &str) -> Result<Package, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let root = PathBuf::from(v["path"].as_str().unwrap_or(""));
    let s = |x: &serde_json::Value| x.as_str().unwrap_or("").to_string();
    let products = v["products"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| Product {
            name: s(&p["name"]),
            kind: p["type"]
                .as_object()
                .and_then(|o| o.keys().next().cloned())
                .unwrap_or_default(),
            targets: p["targets"]
                .as_array()
                .into_iter()
                .flatten()
                .map(s)
                .collect(),
        })
        .collect();
    let mut targets: Vec<Target> = v["targets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| {
            let path = root.join(t["path"].as_str().unwrap_or(""));
            let first_source = t["sources"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|f| f.as_str())
                .map(|f| path.join(f));
            Target {
                name: s(&t["name"]),
                kind: s(&t["type"]),
                path,
                first_source,
            }
        })
        .collect();
    let rank = |k: &str| match k {
        "executable" => 0,
        "library" => 1,
        "macro" => 2,
        "plugin" => 3,
        "test" => 5,
        _ => 4,
    };
    targets.sort_by(|a, b| (rank(&a.kind), &a.name).cmp(&(rank(&b.kind), &b.name)));
    let deps = v["dependencies"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| {
            let path = d["path"].as_str().map(PathBuf::from);
            let r = &d["requirement"];
            let requirement = if path.is_some() || d["type"] == "fileSystem" {
                "local".to_string()
            } else if let Some(range) = r["range"].as_array().and_then(|a| a.first()) {
                format!(
                    "{}..<{}",
                    s(&range["lower_bound"]),
                    s(&range["upper_bound"])
                )
            } else if let Some(b) = r["branch"].as_array().and_then(|a| a.first()) {
                format!("branch {}", s(b))
            } else if let Some(x) = r["exact"].as_array().and_then(|a| a.first()) {
                s(x)
            } else if let Some(x) = r["revision"].as_array().and_then(|a| a.first()) {
                s(x).chars().take(7).collect()
            } else {
                String::new()
            };
            Dependency {
                identity: s(&d["identity"]),
                location: d["url"]
                    .as_str()
                    .or(d["path"].as_str())
                    .unwrap_or("")
                    .to_string(),
                requirement,
                pinned: None,
                path,
            }
        })
        .collect();
    let platforms = v["platforms"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|p| {
            let name = match p["name"].as_str().unwrap_or("") {
                "macos" => "macOS",
                "ios" => "iOS",
                "tvos" => "tvOS",
                "watchos" => "watchOS",
                "visionos" => "visionOS",
                "maccatalyst" => "Mac Catalyst",
                other => other,
            };
            format!("{name} {}", s(&p["version"]))
        })
        .collect();
    Ok(Package {
        name: s(&v["name"]),
        manifest: root.join("Package.swift"),
        tools_version: s(&v["tools_version"]),
        platforms,
        products,
        targets,
        deps,
    })
}

/// `Package.resolved`'s pins (versions 1 to 3): each identity's version,
/// else branch, else short revision.
pub fn parse_resolved(json: &str) -> std::collections::HashMap<String, String> {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(json) else {
        return Default::default();
    };
    let pins = v["pins"]
        .as_array()
        .or_else(|| v["object"]["pins"].as_array());
    pins.into_iter()
        .flatten()
        .filter_map(|p| {
            let id = p["identity"]
                .as_str()
                .map(str::to_string)
                .or_else(|| p["package"].as_str().map(str::to_lowercase))?;
            let st = &p["state"];
            let pinned = st["version"]
                .as_str()
                .map(str::to_string)
                .or_else(|| st["branch"].as_str().map(|b| format!("branch {b}")))
                .or_else(|| st["revision"].as_str().map(|r| r.chars().take(7).collect()))?;
            Some((id, pinned))
        })
        .collect()
}

enum SyncMsg {
    Event(BuildEvent),
    Done(Result<Package, String>),
}

/// What a sync runs before describing the package.
#[derive(Clone, Copy, PartialEq)]
enum Before {
    Nothing,
    Resolve,
    Update,
}

struct SwiftPmSync {
    sync_on_change: bool,
    /// The Xcode view's state, and the container it shows (D-337).
    navigator: Rc<xcode_view::View>,
    navigator_for: Option<PathBuf>,
    /// The `xcode.container` setting (D-336).
    container: String,
    root: PathBuf,
    view: Rc<window::View>,
    rx: Option<Receiver<SyncMsg>>,
    events: Vec<BuildEvent>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The Xcode code-insight question (D-341): asked this run, and the
    /// dialog showing with its answer.
    asked: bool,
    question: Option<(oxide_ui::kit::WidgetId, Rc<std::cell::Cell<Option<usize>>>)>,
    /// Actions for the workbench (restart the language servers).
    actions: Vec<Action>,
    /// The active container, found when the setting or the folder's
    /// containers change, not on every wake: finding it walks the folder,
    /// which every poll did, milliseconds a time (D-360).
    active: Option<xcode::Container>,
    /// The container whose `buildServer.json` was last checked.
    bsp_for: Option<PathBuf>,
}

impl SwiftPmSync {
    /// The active Xcode container and the folder its `buildServer.json`
    /// goes in (where sourcekit-lsp roots).
    fn xcode_root(&self) -> Option<(PathBuf, PathBuf)> {
        let c = self.active.clone()?;
        let dir = c.path.parent()?.to_path_buf();
        Some((dir, c.path))
    }

    /// Write `buildServer.json` and restart sourcekit-lsp to read it.
    fn set_up_build_server(&mut self) {
        let Some((dir, container)) = self.xcode_root() else {
            return;
        };
        match bsp::write_config(&dir, &container) {
            Ok(true) => self
                .actions
                .push(oxide_ui::kit::actions::RESTART_LANGUAGE_SERVERS),
            Ok(false) => {}
            Err(e) => self.events.push(BuildEvent::Output {
                text: format!("Can't write {}: {e}\n", dir.join(bsp::FILE).display()),
                kind: OutputKind::Err,
            }),
        }
    }

    /// Ask once whether to set up code insight (no `buildServer.json`
    /// yet, not declined); keep OxIDE's own file current.
    fn build_server(&mut self, tree: &mut WidgetTree) {
        if let Some((dialog, choice)) = &self.question {
            let Some(answer) = choice.get() else {
                return;
            };
            tree.close_overlay(*dialog);
            self.question = None;
            if answer == 0 {
                self.set_up_build_server();
            } else if let Some((dir, _)) = self.xcode_root() {
                bsp::decline(&dir);
            }
            return;
        }
        let Some((dir, container)) = self.xcode_root() else {
            return;
        };
        // Once per container (and after `buildServer.json` changes), not
        // on every wake: it reads files.
        if self.bsp_for.as_ref() == Some(&container) {
            return;
        }
        self.bsp_for = Some(container);
        if bsp::is_ours(&dir) {
            // The program or the container may have moved.
            self.set_up_build_server();
            return;
        }
        if self.asked || dir.join(bsp::FILE).exists() || bsp::declined(&dir) {
            return;
        }
        self.asked = true;
        let (dialog, choice) = oxide_ui::kit::widgets::Dialog::show(
            tree,
            "Set up code insight for this Xcode project?",
            &[
                "Completion, navigation and errors across files need a build server.",
                "OxIDE can be it: it adds buildServer.json to the project's folder, naming OxIDE.",
                "Add it to .gitignore, or commit it if everyone uses OxIDE.",
            ],
            &["Set Up", "Not Now"],
            0,
            1,
        );
        self.question = Some((dialog, choice));
    }
    fn new(root: PathBuf, view: Rc<window::View>, navigator: Rc<xcode_view::View>) -> Self {
        view.has_package.set(root.join("Package.swift").is_file());
        let sync = Self {
            sync_on_change: true,
            navigator,
            navigator_for: None,
            container: "auto".into(),
            root,
            view,
            rx: None,
            events: Vec::new(),
            cancel: Default::default(),
            asked: false,
            question: None,
            actions: Vec::new(),
            active: None,
            bsp_for: None,
        };
        let mut sync = sync;
        sync.refresh_xcode();
        sync
    }

    /// The Xcode view's model, read again for the active container (or
    /// for `force`: its project files changed).
    fn refresh_navigator(&mut self, force: bool) {
        let active = self.active.as_ref().map(|c| c.path.clone());
        if !force && active == self.navigator_for {
            return;
        }
        self.navigator_for = active.clone();
        *self.navigator.projects.borrow_mut() = active
            .map(|c| xcode_model::projects_of(&c))
            .unwrap_or_default();
        self.navigator.dirty.set(true);
    }

    /// The folder's Xcode containers into the window, the active one
    /// marked (ADR 0016).
    fn refresh_xcode(&mut self) {
        let all = xcode::containers(&self.root);
        self.active = xcode::pick(&all, &self.root, &self.container);
        self.refresh_navigator(false);
        let active = self.active.clone();
        let rows: Vec<window::XcodeRow> = all
            .into_iter()
            .map(|c| {
                let on = active.as_ref() == Some(&c);
                (c.name(), c.path, on)
            })
            .collect();
        if *self.view.xcode.borrow() != rows {
            *self.view.xcode.borrow_mut() = rows;
            self.view.dirty.set(true);
        }
    }

    fn spawn(&mut self, waker: Waker, before: Before) {
        // Only an Xcode project here: nothing for SwiftPM to sync.
        if !self.view.has_package.get() {
            self.refresh_xcode();
            self.view.dirty.set(true);
            return;
        }
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let cancel: std::sync::Arc<std::sync::atomic::AtomicBool> = Default::default();
        self.cancel = cancel.clone();
        let (tx, rx) = channel();
        let root = self.root.clone();
        let swift = oxide_lang_swift::tool_for("swift", &root);
        let name = root
            .file_name()
            .map_or_else(|| "package".into(), |n| n.to_string_lossy().into_owned());
        std::thread::Builder::new()
            .name("swiftpm-sync".into())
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
                let step = |id: u32, title: &str, args: &[&str]| {
                    send(BuildEvent::Step {
                        id,
                        title: title.into(),
                    });
                    send(BuildEvent::Output {
                        text: format!("{swift} {}\n", args.join(" ")),
                        kind: OutputKind::Command,
                    });
                    let t = Instant::now();
                    let out = run_cancellable(
                        std::process::Command::new(&swift)
                            .args(args)
                            .current_dir(&root),
                        &cancel,
                    );
                    let ok = matches!(&out, Ok(o) if o.status.success());
                    match &out {
                        Ok(o) => {
                            let err = String::from_utf8_lossy(&o.stderr);
                            if !err.is_empty() {
                                send(BuildEvent::Output {
                                    text: err.into_owned(),
                                    kind: OutputKind::Err,
                                });
                            }
                        }
                        Err(e) => send(BuildEvent::Output {
                            text: format!("can't run swift: {e}\n"),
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
                let version = step(1, "Getting toolchain version", &["--version"]);
                if let Some(v) = &version {
                    send(BuildEvent::Output {
                        text: String::from_utf8_lossy(&v.stdout).into_owned(),
                        kind: OutputKind::Out,
                    });
                }
                match before {
                    Before::Resolve => {
                        step(2, "Resolving dependencies", &["package", "resolve"]);
                    }
                    Before::Update => {
                        step(2, "Updating dependencies", &["package", "update"]);
                    }
                    Before::Nothing => {}
                }
                let described = step(
                    3,
                    "Reading the package",
                    &["package", "describe", "--type", "json"],
                );
                let stopped = cancel.load(std::sync::atomic::Ordering::Relaxed);
                let result = match described {
                    _ if stopped => Err("stopped".into()),
                    Some(o) => parse_describe(&String::from_utf8_lossy(&o.stdout)).map(|mut p| {
                        let pins = std::fs::read_to_string(root.join("Package.resolved"))
                            .map(|t| parse_resolved(&t))
                            .unwrap_or_default();
                        for d in &mut p.deps {
                            d.pinned = pins.get(&d.identity).cloned();
                        }
                        p
                    }),
                    None if version.is_none() => Err("can't run swift".into()),
                    None => Err("swift package describe failed".into()),
                };
                if let Ok(p) = &result {
                    send(BuildEvent::Output {
                        text: format!(
                            "{}: {} products, {} targets, {} dependencies\n",
                            p.name,
                            p.products.len(),
                            p.targets.len(),
                            p.deps.len()
                        ),
                        kind: OutputKind::Out,
                    });
                }
                send(BuildEvent::Finished {
                    ok: result.is_ok(),
                    message: result.as_ref().err().cloned(),
                });
                let _ = tx.send(SyncMsg::Done(result));
                waker.wake();
            })
            .expect("spawn swiftpm-sync");
        self.rx = Some(rx);
    }
}

/// Run `cmd` to the end, its output collected, unless `cancel` is set
/// first: then it's killed. As `Command::output`.
pub(crate) fn run_cancellable(
    cmd: &mut std::process::Command,
    cancel: &std::sync::atomic::AtomicBool,
) -> std::io::Result<std::process::Output> {
    use std::io::Read;
    use std::process::Stdio;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            buf
        })
    };
    let out = reader(
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let err = reader(
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    );
    let status = loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            let _ = child.kill();
            break child.wait()?;
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    };
    Ok(std::process::Output {
        status,
        stdout: out.join().unwrap_or_default(),
        stderr: err.join().unwrap_or_default(),
    })
}

impl BackgroundTask for SwiftPmSync {
    fn start(&mut self, waker: Waker) {
        self.spawn(waker, Before::Nothing);
    }

    fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    fn poll(&mut self, tree: &mut WidgetTree) -> Option<String> {
        self.build_server(tree);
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
            *self.view.package.borrow_mut() = Some(r);
            self.view.dirty.set(true);
        }
        window::sync(tree, &self.view);
        xcode_view::sync(tree, &self.navigator);
        None
    }

    fn take_opens(&mut self) -> Vec<PathBuf> {
        let mut opens = std::mem::take(&mut *self.view.opens.borrow_mut());
        opens.append(&mut self.navigator.opens.borrow_mut());
        opens
    }

    fn build_events(&mut self) -> Vec<BuildEvent> {
        std::mem::take(&mut self.events)
    }

    fn progress(&self) -> Option<TaskProgress> {
        self.rx.is_some().then(|| TaskProgress {
            title: "Syncing Swift package".into(),
            detail: Some("swift package describe".into()),
            fraction: None,
        })
    }

    fn settings_changed(&mut self, settings: &Settings) {
        self.sync_on_change = settings.bool("swiftpm.sync_on_change");
        self.container = settings.text(xcode::CONTAINER);
        xcode::set_setting(&self.container);
        self.refresh_xcode();
    }

    /// The manifest or the pins changed: sync again (`describe` doesn't
    /// write `Package.resolved`; `resolve` and `update` do, after which
    /// their own sync is under way).
    fn files_changed(&mut self, paths: &[PathBuf], waker: &Waker) {
        // A project file, or a file in the folder (synchronized folders
        // list what's on disk): the Xcode view reads it again.
        // Not build output, which a build (or a preview's) writes by the
        // thousand: each would read the project files again (D-360).
        let built = |p: &PathBuf| {
            p.components().any(|c| {
                let c = c.as_os_str().to_string_lossy();
                matches!(
                    c.as_ref(),
                    ".build" | ".git" | ".swiftpm" | "DerivedData" | "build"
                )
            })
        };
        let mine: Vec<&PathBuf> = paths.iter().filter(|p| !built(p)).collect();
        if mine
            .iter()
            .any(|p| p.file_name().is_some_and(|n| n == bsp::FILE))
        {
            self.bsp_for = None;
        }
        let container = |p: &&&PathBuf| {
            p.components().any(|c| {
                let c = Path::new(c.as_os_str());
                c.extension()
                    .is_some_and(|x| x == "xcodeproj" || x == "xcworkspace")
            })
        };
        if mine.iter().any(|p| container(&p)) {
            // A container added, removed or edited: find them again.
            self.refresh_xcode();
            self.refresh_navigator(true);
        } else if self.navigator_for.is_some() && !mine.is_empty() {
            self.refresh_navigator(true);
        }
        if self.sync_on_change
            && self.rx.is_none()
            && paths.iter().any(|p| {
                p.file_name()
                    .is_some_and(|n| n == "Package.swift" || n == "Package.resolved")
            })
        {
            self.spawn(waker.clone(), Before::Nothing);
        }
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        if *action == SETUP_BUILD_SERVER {
            self.set_up_build_server();
            return true;
        }
        let before = if *action == SYNC {
            Before::Nothing
        } else if *action == RESOLVE {
            Before::Resolve
        } else if *action == UPDATE {
            Before::Update
        } else if *action == SYNC_STOP {
            self.cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return self.rx.is_some();
        } else {
            return false;
        };
        self.spawn(waker.clone(), before);
        true
    }
}

/// A package's folders (D-382): beside `Package.swift`, `Sources` is
/// sources and `Tests` test sources.
fn folder_kind(name: &str, siblings: &[&str]) -> Option<oxide_ui::tree::FolderKind> {
    use oxide_ui::tree::FolderKind;
    if !siblings.contains(&"Package.swift") {
        return None;
    }
    match name {
        "Sources" => Some(FolderKind::Sources),
        "Tests" => Some(FolderKind::TestSources),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESCRIBE: &str = r#"{
      "dependencies": [
        { "identity": "swift-argument-parser", "requirement": { "range": [ { "lower_bound": "1.3.0", "upper_bound": "2.0.0" } ] }, "type": "sourceControl", "url": "https://github.com/apple/swift-argument-parser.git" },
        { "identity": "kit", "path": "/w/Kit", "type": "fileSystem" }
      ],
      "name": "Greeter", "path": "/w/Greeter",
      "platforms": [ { "name": "macos", "version": "14.0" }, { "name": "ios", "version": "17.0" } ],
      "products": [
        { "name": "Greeter", "targets": ["Greeter"], "type": { "library": ["automatic"] } },
        { "name": "greet", "targets": ["greet"], "type": { "executable": null } }
      ],
      "targets": [
        { "name": "greet", "path": "Sources/greet", "sources": ["main.swift"], "type": "executable" },
        { "name": "GreeterTests", "path": "Tests/GreeterTests", "sources": ["GreeterTests.swift"], "type": "test" },
        { "name": "Greeter", "path": "Sources/Greeter", "sources": ["Greeter.swift", "GreetingCard.swift"], "type": "library" }
      ],
      "tools_version": "6.0"
    }"#;

    #[test]
    fn reads_the_package() {
        let p = parse_describe(DESCRIBE).unwrap();
        assert_eq!(p.name, "Greeter");
        assert_eq!(p.manifest, PathBuf::from("/w/Greeter/Package.swift"));
        assert_eq!(p.platforms, ["macOS 14.0", "iOS 17.0"]);
        let products: Vec<(&str, &str)> = p
            .products
            .iter()
            .map(|x| (x.name.as_str(), x.kind.as_str()))
            .collect();
        assert_eq!(products, [("Greeter", "library"), ("greet", "executable")]);
        let targets: Vec<&str> = p.targets.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(targets, ["greet", "Greeter", "GreeterTests"]);
        assert_eq!(
            p.targets[1].first_source,
            Some(PathBuf::from("/w/Greeter/Sources/Greeter/Greeter.swift"))
        );
        assert_eq!(p.deps[0].requirement, "1.3.0..<2.0.0");
        assert_eq!(p.deps[1].requirement, "local");
        assert_eq!(p.deps[1].path, Some(PathBuf::from("/w/Kit")));
    }

    #[test]
    fn reads_pins() {
        let v2 = r#"{ "pins": [ { "identity": "swift-argument-parser", "kind": "remoteSourceControl",
            "location": "https://github.com/apple/swift-argument-parser.git",
            "state": { "revision": "0123456789abcdef", "version": "1.5.0" } },
            { "identity": "edge", "state": { "branch": "main", "revision": "fedcba987" } } ], "version": 2 }"#;
        let pins = parse_resolved(v2);
        assert_eq!(pins["swift-argument-parser"], "1.5.0");
        assert_eq!(pins["edge"], "branch main");
        let v1 = r#"{ "object": { "pins": [ { "package": "Yams", "state": { "version": "5.0.6" } } ] }, "version": 1 }"#;
        assert_eq!(parse_resolved(v1)["yams"], "5.0.6");
    }

    #[test]
    fn detects_packages() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/swift-package")
            .canonicalize()
            .unwrap();
        assert!(SwiftProfile.detect(&fixture));
        assert!(!SwiftProfile.detect(&fixture.join("Sources")));
        assert_eq!(
            SwiftProfile.project_root(&fixture.join("Sources/Greeter/Greeter.swift")),
            Some(fixture)
        );
    }
}
