//! The Rust profile (D-070, ADR 0006): Cargo, as RustRover has it. The
//! language itself (grammar, rust-analyzer, runnables) is
//! `oxide-lang-rust`; this detects Cargo projects and adds:
//! - a **Cargo** tool window (packages and targets) on the right;
//! - **Cargo sync**: `cargo metadata` on a worker thread, automatically on
//!   start, when a manifest changes and on demand (Sync Cargo Project),
//!   its steps and output in the Build tool window's Sync tab (D-252);
//! - Cargo's file icons and its `target` folder excluded;
//! - `cargo run` / `cargo test` for the language's runnables (D-142);
//! - Clippy on save, as rust-analyzer settings (D-125).

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use oxide_ui::Waker;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, scroll_view};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_workbench::language::FileIcon;
use oxide_workbench::language::ServerConfig;
use oxide_workbench::profile::{
    BackgroundTask, BuildEvent, Contributions, LanguageProfile, OutputKind, TaskProgress,
};
use oxide_workbench::settings::{SettingDef, Settings};

/// A bundled icon (our own SVGs: parsing can't fail at run time).
fn icon(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}
use oxide_workbench::{Anchor, ToolWindow};
use serde_json::json;

/// RustRover's "Refresh Cargo Project".
pub const SYNC: Action = Action::new("cargo.sync");
/// Stop a sync under way (the Build window's Stop, D-254).
pub const SYNC_STOP: Action = Action::new("cargo.syncStop");

pub struct RustProfile;

impl LanguageProfile for RustProfile {
    fn id(&self) -> &'static str {
        "rust"
    }

    fn name(&self) -> &'static str {
        "Rust"
    }

    fn detect(&self, root: &Path) -> bool {
        root.join("Cargo.toml").is_file()
    }

    /// A file opens its Cargo workspace (RustRover does the same).
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        cargo_root(file)
    }

    fn activate(&self, root: &Path) -> Contributions {
        let list: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let slot = list.clone();
        Contributions {
            // Cargo's build output.
            excluded_dirs: vec!["target"],
            // Agents' worktrees build into the project's own target folder
            // (D-267): no build from scratch per worktree. Cargo locks it,
            // so builds in two at once take turns.
            agent_env: vec![(
                "CARGO_TARGET_DIR".to_string(),
                root.join("target").display().to_string(),
            )],
            // Clippy after every save, autosaves included (D-125, Chris's
            // choice); results are pushed per file.
            server_settings: Vec::new(),
            // The Cargo page in Settings (D-160): on-save checks configure
            // rust-analyzer; syncing configures the sync task.
            settings: vec![
                SettingDef::bool("cargo.check_on_save", "Check on save", PAGE, true)
                    .help("Runs the check command after every save, autosaves included.")
                    .per_project(),
                SettingDef::choice(
                    "cargo.check_command",
                    "Check command",
                    PAGE,
                    &[("clippy", "cargo clippy"), ("check", "cargo check")],
                    "clippy",
                )
                .per_project(),
                SettingDef::bool(
                    "cargo.sync_on_change",
                    "Sync when Cargo.toml changes",
                    PAGE,
                    true,
                ),
            ],
            server_config: vec![ServerConfig {
                language: "rust",
                apply: configure,
            }],
            // intellij-rust's New UI icons (MIT; see icons/README.md).
            file_icons: vec![
                FileIcon {
                    names: vec!["Cargo.toml"],
                    extensions: vec![],
                    icon: icon(include_bytes!("../icons/cargo.svg")),
                },
                FileIcon {
                    names: vec!["Cargo.lock"],
                    extensions: vec![],
                    icon: icon(include_bytes!("../icons/cargoLock.svg")),
                },
            ],
            tool_windows: vec![ToolWindow {
                controls: oxide_workbench::Controls::default(),
                id: "cargo".into(),
                title: "Cargo".into(),
                anchor: Anchor::Right,
                icon: Some(icon(include_bytes!("../icons/cargoToolWindow.svg"))),
                stripe_label: "Ca".into(),
                keys: None,
                open: false,
                title_accessory: None,
                content: Box::new(move |tree: &mut WidgetTree, _| {
                    let host = tree.add(Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::percent(1.0),
                            height: Dimension::auto(),
                        },
                        ..Default::default()
                    }));
                    let pad = LengthPercentage::length(10.0);
                    let (_, doc) = scroll_view(
                        tree,
                        host,
                        Style {
                            padding: oxide_ui::kit::taffy::Rect {
                                left: pad,
                                right: pad,
                                top: pad,
                                bottom: pad,
                            },
                            gap: oxide_ui::kit::taffy::Size {
                                width: pad,
                                height: LengthPercentage::length(4.0),
                            },
                            ..Default::default()
                        },
                    );
                    tree.add_child(doc, Label::new("Syncing…").color(theme::TEXT_MUTED));
                    slot.set(Some(doc));
                    host
                }),
            }],
            actions: vec![(SYNC, "Sync Cargo Project".into(), None)],
            tasks: vec![Box::new(CargoSync::new(root.to_path_buf(), list))],
        }
    }
}

/// The Cargo workspace `file` is in (the one rust-analyzer loads).
pub fn cargo_root(file: &Path) -> Option<PathBuf> {
    oxide_lang_rust::workspace_root(file)
}

/// A package from `cargo metadata`.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub name: String,
    pub version: String,
    /// `(kind, name)`, e.g. `("bin", "oxide")`.
    pub targets: Vec<(String, String)>,
}

/// Parse `cargo metadata --format-version 1 --no-deps` output: the
/// workspace members, sorted by name.
pub fn parse_metadata(json: &str) -> Result<Vec<Package>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut packages: Vec<Package> = v["packages"]
        .as_array()
        .ok_or("no packages in cargo metadata")?
        .iter()
        .map(|p| Package {
            name: p["name"].as_str().unwrap_or("?").to_string(),
            version: p["version"].as_str().unwrap_or("").to_string(),
            targets: p["targets"]
                .as_array()
                .map(|ts| {
                    ts.iter()
                        .map(|t| {
                            let kind = t["kind"]
                                .as_array()
                                .and_then(|k| k.first())
                                .and_then(|k| k.as_str())
                                .unwrap_or("");
                            (
                                kind.to_string(),
                                t["name"].as_str().unwrap_or("").to_string(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect();
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(packages)
}

/// What the sync's worker sends: build events as it goes, then the
/// packages (or why not).
enum SyncMsg {
    Event(BuildEvent),
    Done(Result<Vec<Package>, String>),
}

/// Runs `cargo metadata` off the UI thread and fills the Cargo tool window.
/// The Cargo page in Settings (Languages & Frameworks).
const PAGE: &str = "Languages & Frameworks/Rust/Cargo";

/// The Cargo page's settings on rust-analyzer: checking on save (D-125,
/// D-160).
fn configure(s: &Settings, server: &mut oxide_workbench::language::LanguageServer) {
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({
            "checkOnSave": s.bool("cargo.check_on_save"),
            "check": { "command": s.text("cargo.check_command") },
        }),
    );
}

struct CargoSync {
    /// Sync again when a manifest changes (settings).
    sync_on_change: bool,
    root: PathBuf,
    list: Rc<Cell<Option<WidgetId>>>,
    rx: Option<Receiver<SyncMsg>>,
    /// Build events not yet taken by the Build window (D-252).
    events: Vec<BuildEvent>,
    /// The sync under way stops when this is set (D-254).
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl CargoSync {
    fn new(root: PathBuf, list: Rc<Cell<Option<WidgetId>>>) -> Self {
        Self {
            sync_on_change: true,
            root,
            list,
            rx: None,
            events: Vec::new(),
            cancel: Default::default(),
        }
    }

    /// Sync on a worker, as RustRover's: the toolchain's version, then
    /// the workspace (D-252). Each step's command, output and time go to
    /// the Build window.
    fn spawn(&mut self, waker: Waker) {
        // One at a time: a sync under way stops for the new one.
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let cancel: std::sync::Arc<std::sync::atomic::AtomicBool> = Default::default();
        self.cancel = cancel.clone();
        let (tx, rx) = channel();
        let root = self.root.clone();
        let name = root
            .file_name()
            .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
        std::thread::Builder::new()
            .name("cargo-sync".into())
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
                // One step: run `cargo args`, its output to the console.
                let step = |id: u32, title: &str, args: &[&str]| {
                    send(BuildEvent::Step {
                        id,
                        title: title.into(),
                    });
                    send(BuildEvent::Output {
                        text: format!("cargo {}\n", args.join(" ")),
                        kind: OutputKind::Command,
                    });
                    let t = Instant::now();
                    let out = run_cancellable(
                        std::process::Command::new("cargo")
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
                            text: format!("can't run cargo: {e}\n"),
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
                let metadata = step(
                    2,
                    "Updating workspace info",
                    &["metadata", "--format-version", "1", "--no-deps"],
                );
                let stopped = cancel.load(std::sync::atomic::Ordering::Relaxed);
                let result = match metadata {
                    _ if stopped => Err("stopped".into()),
                    Some(o) => parse_metadata(&String::from_utf8_lossy(&o.stdout)),
                    None if version.is_none() => Err("can't run cargo".into()),
                    None => Err("cargo metadata failed".into()),
                };
                if let Ok(packages) = &result {
                    let n = packages.len();
                    send(BuildEvent::Output {
                        text: format!(
                            "{n} package{} in the workspace\n",
                            if n == 1 { "" } else { "s" }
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
            .expect("spawn cargo-sync");
        self.rx = Some(rx);
    }
}

/// Run `cmd` to the end, its output collected, unless `cancel` is set
/// first: then it's killed (D-254). As `Command::output`.
fn run_cancellable(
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
    // Read both pipes as it runs (a full pipe would stall it).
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

impl BackgroundTask for CargoSync {
    fn start(&mut self, waker: Waker) {
        self.spawn(waker);
    }

    /// The sync's events into `events`; its packages, once done, into the
    /// Cargo window. Nothing for the status bar: the sync reports in the
    /// Build window (D-252).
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
        let result = result?;
        let list = self.list.get()?;
        for c in tree.children(list).to_vec() {
            tree.remove(c);
        }
        match result {
            Ok(packages) => {
                for p in &packages {
                    tree.add_child(list, Label::new(format!("{}  {}", p.name, p.version)));
                    for (kind, name) in &p.targets {
                        tree.add_child(
                            list,
                            Label::new(format!("    {kind}: {name}"))
                                .color(theme::TEXT_MUTED)
                                .size(12.0),
                        );
                    }
                }
                None
            }
            Err(e) => {
                tree.add_child(
                    list,
                    Label::new(format!("Cargo sync failed: {e}")).color(theme::TEXT_MUTED),
                );
                None
            }
        }
    }

    fn build_events(&mut self) -> Vec<BuildEvent> {
        std::mem::take(&mut self.events)
    }

    fn progress(&self) -> Option<TaskProgress> {
        self.rx.is_some().then(|| TaskProgress {
            title: "Syncing Cargo project".into(),
            detail: Some("cargo metadata".into()),
            fraction: None,
        })
    }

    /// A manifest changed: sync again, as RustRover does by default for
    /// external changes. Not on `Cargo.lock`: `cargo metadata` writes it.
    fn settings_changed(&mut self, settings: &Settings) {
        self.sync_on_change = settings.bool("cargo.sync_on_change");
    }

    fn files_changed(&mut self, paths: &[PathBuf], waker: &Waker) {
        if self.sync_on_change
            && paths
                .iter()
                .any(|p| p.file_name().is_some_and(|n| n == "Cargo.toml"))
        {
            self.spawn(waker.clone());
        }
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        if *action == SYNC {
            self.spawn(waker.clone());
            return true;
        }
        if *action == SYNC_STOP {
            self.cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return self.rx.is_some();
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::language::Language;

    #[test]
    fn detects_cargo_projects_and_contributes_cargo() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/axum-service")
            .canonicalize()
            .unwrap();
        assert!(RustProfile.detect(&fixture));
        assert!(
            !RustProfile.detect(&fixture.join("src")),
            "no Cargo.toml there"
        );
        let c = RustProfile.activate(&fixture);
        assert_eq!(c.tool_windows[0].anchor, Anchor::Right);
        // Clippy on save, from the settings' defaults, over the language's
        // settings (D-160).
        let lang = oxide_lang_rust::Rust.contributions();
        let mut settings = oxide_workbench::settings::Settings::default();
        settings.declare(c.settings.clone());
        settings.declare(lang.settings);
        let mut configs = c.server_config;
        configs.extend(lang.server_config);
        let servers =
            oxide_workbench::language::configured(&lang.language_servers, &configs, &settings);
        assert_eq!(servers[0].settings["checkOnSave"], true);
        assert_eq!(servers[0].settings["check"]["command"], "clippy");
        assert_eq!(servers[0].settings["cachePriming"]["enable"], true);
    }

    #[test]
    fn cargo_root_stops_at_the_workspace() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/axum-service")
            .canonicalize()
            .unwrap();
        // The fixture declares its own `[workspace]`, so OxIDE's root (which
        // also has a Cargo.toml further up) isn't chosen.
        assert_eq!(cargo_root(&root.join("src/routes/todos.rs")), Some(root));
    }

    /// Stop (D-254): a command under way is killed once `cancel` is set,
    /// well before it would end; one left alone ends with its output.
    #[cfg(unix)]
    #[test]
    fn a_stopped_command_ends_at_once() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        let cancel = Arc::new(AtomicBool::new(false));
        let c = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(100));
            c.store(true, Ordering::Relaxed);
        });
        let t = Instant::now();
        let out = run_cancellable(std::process::Command::new("sleep").arg("10"), &cancel).unwrap();
        assert!(!out.status.success());
        assert!(t.elapsed().as_secs() < 5, "killed, not waited for");
        let done = AtomicBool::new(false);
        let out = run_cancellable(std::process::Command::new("echo").arg("hi"), &done).unwrap();
        assert_eq!(out.stdout, b"hi\n");
    }

    #[test]
    fn parses_cargo_metadata() {
        let json = r#"{"packages":[
            {"name":"zeta","version":"0.1.0","targets":[{"kind":["lib"],"name":"zeta"}]},
            {"name":"axum-service","version":"0.1.0","targets":[{"kind":["bin"],"name":"axum-service"}]}
        ]}"#;
        let p = parse_metadata(json).unwrap();
        assert_eq!(p[0].name, "axum-service", "sorted");
        assert_eq!(
            p[0].targets,
            [("bin".to_string(), "axum-service".to_string())]
        );
        assert!(parse_metadata("not json").is_err());
    }
}
