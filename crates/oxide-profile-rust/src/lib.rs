//! The Rust profile (D-070, ADR 0006): Cargo, as RustRover has it. The
//! language itself (grammar, rust-analyzer, runnables) is
//! `oxide-lang-rust`; this detects Cargo projects and adds:
//! - a **Cargo** tool window (packages and targets) on the right;
//! - **Cargo sync**: `cargo metadata` on a worker thread, automatically on
//!   start, when a manifest changes and on demand (Sync Cargo Project);
//! - Cargo's file icons and its `target` folder excluded;
//! - `cargo run` / `cargo test` for the language's runnables (D-142);
//! - Clippy on save, as rust-analyzer settings (D-125).

pub mod run;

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
    BackgroundTask, Contributions, DebugRunner, LanguageProfile, Runner, TaskProgress,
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
            // ▶ in the gutter on mains and tests (D-142).
            runners: vec![Runner {
                language: "rust",
                run: Box::new(run::run),
            }],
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
            // Debugging builds with Cargo first (ADR 0009).
            debug_runners: vec![DebugRunner {
                language: "rust",
                prepare: Box::new(run::debug),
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

type SyncResult = (Result<Vec<Package>, String>, f32);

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
    rx: Option<Receiver<SyncResult>>,
}

impl CargoSync {
    fn new(root: PathBuf, list: Rc<Cell<Option<WidgetId>>>) -> Self {
        Self {
            sync_on_change: true,
            root,
            list,
            rx: None,
        }
    }

    fn spawn(&mut self, waker: Waker) {
        let (tx, rx) = channel();
        let root = self.root.clone();
        std::thread::Builder::new()
            .name("cargo-metadata".into())
            .spawn(move || {
                let t = Instant::now();
                let out = std::process::Command::new("cargo")
                    .args(["metadata", "--format-version", "1", "--no-deps"])
                    .current_dir(&root)
                    .output();
                let result = match out {
                    Ok(o) if o.status.success() => {
                        parse_metadata(&String::from_utf8_lossy(&o.stdout))
                    }
                    Ok(o) => Err(String::from_utf8_lossy(&o.stderr)
                        .lines()
                        .next()
                        .unwrap_or("cargo metadata failed")
                        .to_string()),
                    Err(e) => Err(format!("can't run cargo: {e}")),
                };
                let _ = tx.send((result, t.elapsed().as_secs_f32() * 1000.0));
                waker.wake();
            })
            .expect("spawn cargo-metadata");
        self.rx = Some(rx);
    }
}

impl BackgroundTask for CargoSync {
    fn start(&mut self, waker: Waker) {
        self.spawn(waker);
    }

    fn poll(&mut self, tree: &mut WidgetTree) -> Option<String> {
        let (result, ms) = self.rx.as_ref()?.try_recv().ok()?;
        self.rx = None;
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
                let n = packages.len();
                Some(format!(
                    "Cargo: {n} package{} synced ({ms:.0} ms)",
                    if n == 1 { "" } else { "s" }
                ))
            }
            Err(e) => {
                tree.add_child(
                    list,
                    Label::new(format!("Cargo sync failed: {e}")).color(theme::TEXT_MUTED),
                );
                Some("Cargo sync failed".into())
            }
        }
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
        assert_eq!(c.runners[0].language, oxide_lang_rust::Rust.id());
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
