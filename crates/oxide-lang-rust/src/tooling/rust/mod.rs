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

mod cargo_options;
pub(crate) mod cargo_toml;
mod clippy;
pub mod code_style;
mod crate_deps;
mod crates_io;
mod diagrams;
mod features;
mod fmt;
pub mod generate;
mod glancer;
pub mod linter;
mod manifest;
mod model;
pub mod new_crate;
mod repl;
mod semver;
pub mod toolchain;
mod window;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use oxide_ui::Waker;
use oxide_ui::kit::{Action, WidgetTree};
use oxide_workbench::language::FileIcon;
use oxide_workbench::language::ServerConfig;
use oxide_workbench::profile::run_cancellable;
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
/// The Cargo window's Execute Cargo Command (D-619): Run Anything with
/// `cargo ` typed (D-618).
pub const EXECUTE: Action = Action::new("cargo.executeCommand");
/// The Cargo window's Run External Linter (D-619): Clippy in the Build
/// window.
pub const LINT: Action = Action::new("cargo.runExternalLinter");
/// The Cargo window's toggles (S19, intellij-rust's): offline mode, and
/// the external linter on the fly.
pub const TOGGLE_OFFLINE: Action = Action::new("cargo.toggleOffline");
pub const TOGGLE_LINT_ON_FLY: Action = Action::new("cargo.toggleExternalLinter");

pub struct RustProfile;

impl LanguageProfile for RustProfile {
    fn docs(&self) -> Vec<oxide_workbench::docs::DocPage> {
        vec![
            oxide_workbench::docs::page(
                "profile-rust",
                include_str!("../../../docs/profile-rust.md"),
            )
            .with_screenshots(crate::doc_shots::SCREENSHOTS),
        ]
    }

    fn id(&self) -> &'static str {
        "rust"
    }

    fn name(&self) -> &'static str {
        "Rust"
    }

    /// A `Cargo.toml` in the project, or in a folder in it: a folder of
    /// Cargo projects, which can be attached (D-753).
    fn detect(&self, root: &Path) -> bool {
        root.join("Cargo.toml").is_file()
            || std::fs::read_dir(root).is_ok_and(|d| {
                d.flatten().any(|e| {
                    let name = e.file_name();
                    let name = name.to_string_lossy();
                    !name.starts_with('.')
                        && name != "target"
                        && e.path().join("Cargo.toml").is_file()
                })
            })
    }

    /// A file opens its Cargo workspace (RustRover does the same).
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        cargo_root(file)
    }

    fn activate(&self, root: &Path) -> Contributions {
        // The Cargo window (D-290): the sync fills it.
        let view: Rc<window::View> = Rc::default();
        *view.root_name.borrow_mut() = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let shown = view.clone();
        let features_view = view.clone();
        let anything_view = view.clone();
        let complete_view = view.clone();
        let notice_view = view.clone();
        let generation_view = view.clone();
        let notice_root = root.to_path_buf();
        Contributions {
            // The Rust REPL (D-913).
            repls: vec![repl::repl()],
            // Build files (D-703): an agent's write of one makes the next
            // check on saving ask first. Cargo's: a build script, the manifests, Cargo's configuration and the toolchain file (proc-macro crates' sources also run when checked; they aren't named here).
            build_files: vec!["build.rs", "Cargo.toml", ".cargo/config.toml", ".cargo/config", "rust-toolchain.toml", "rust-toolchain"],
            // Cargo's build output.
            excluded_dirs: vec!["target"],
            nested_files: vec!["Cargo.toml: Cargo.lock"],
            // RustRover's reload after Cargo.toml changes, and Load Cargo
            // Changes (S22): the platform's policy decides.
            project_reload: Some(oxide_workbench::profile::ProjectReload {
                names: vec!["Cargo.toml"],
                title: "Load Cargo Changes",
                action: SYNC,
            }),
            folder_kinds: vec![folder_kind],
            // Agents' worktrees build into the project's own target folder
            // (D-267): no build from scratch per worktree. Cargo locks it,
            // so builds in two at once take turns.
            agent_env: vec![(
                "CARGO_TARGET_DIR".to_string(),
                root.join("target").display().to_string(),
            )],
            // Clippy after every save, autosaves included (D-125, the maintainer's
            // choice); results are pushed per file.
            server_settings: Vec::new(),
            // The Cargo page in Settings (D-160): on-save checks configure
            // rust-analyzer; syncing configures the sync task.
            settings: linter::settings()
                .into_iter()
                .chain([
                // The toolchain (D-754), RustRover's Settings ▸ Rust:
                // which one, what it is, where the standard library is. The
                // profile's, not the language's (D-758): finding it runs
                // rustc and rustup in the project (its `rust-toolchain.toml`
                // chooses which), so never while the profile is off (Safe
                // Mode, a project without Cargo).
                SettingDef::choice_with(
                    toolchain::SETTING,
                    "Toolchain",
                    crate::PAGE,
                    toolchain::choices,
                    "",
                )
                .help("rustup's toolchain for the project: Cargo, rustc and rust-analyzer run with it (`RUSTUP_TOOLCHAIN`).")
                .section("Toolchain")
                .per_project(),
                SettingDef::info(
                    "rust.toolchain.version",
                    "Toolchain version",
                    crate::PAGE,
                    toolchain::version_line,
                )
                .section("Toolchain"),
                SettingDef::info(
                    "rust.toolchain.location",
                    "Toolchain location",
                    crate::PAGE,
                    toolchain::location_line,
                )
                .section("Toolchain"),
                SettingDef::info(
                    "rust.toolchain.stdlib",
                    "Standard library",
                    crate::PAGE,
                    toolchain::stdlib_line,
                )
                .section("Toolchain"),
                SettingDef::button(
                    "rust.toolchain.install",
                    "Install Rustup",
                    crate::PAGE,
                    toolchain::INSTALL_RUSTUP,
                )
                .help("Downloads rustup's installer from https://sh.rustup.rs and runs it (`sh rustup-init.sh -y`), installing the stable toolchain; its output is in the Build window.")
                .section("Toolchain"),
                SettingDef::button(
                    "rust.toolchain.stdlib_download",
                    "Download via Rustup",
                    crate::PAGE,
                    toolchain::DOWNLOAD_STDLIB,
                )
                .help("Installs the standard library's sources for the toolchain (`rustup component add rust-src`).")
                .section("Toolchain"),
                // RustRover's toolchain update notification (S19).
                SettingDef::bool(
                    toolchain::CHECK_UPDATES,
                    "Check for toolchain updates",
                    crate::PAGE,
                    true,
                )
                .help("Once each time OxIDE starts, `rustup check` asks rustup's servers whether the project's toolchain has a newer release; if it has, a notification over Rust files offers to update it.")
                .section("Toolchain"),
                // Commit Options' Run rustfmt (D-652), intellij-rust's
                // `RsVcsConfiguration.rustFmt`: off to start.
                SettingDef::bool(
                    "rust.commit.rustfmt",
                    "Run rustfmt",
                    "Version Control/Commit",
                    false,
                )
                .section("Commit Checks")
                .help("Formats the Rust files being committed with rustfmt before the commit.")
                .per_project(),
                // RustRover's Add crate dependencies on paste (S23).
                SettingDef::bool(
                    crate_deps::ON_PASTE,
                    "Offer to add crate dependencies on paste",
                    PAGE,
                    true,
                )
                .help("Pasted Rust code that uses crates the package doesn't depend on asks whether to add them to its Cargo.toml (at their newest versions on crates.io)."),
                // RustRover's Offline mode (S19).
                SettingDef::bool(toolchain::OFFLINE, "Offline mode", PAGE, false)
                    .help("Cargo uses only what's downloaded already: syncing, builds, runs and rust-analyzer run with CARGO_NET_OFFLINE=true, as --offline does.")
                    .per_project(),
                // What rust-analyzer analyses (D-599): RustRover's feature
                // toggles and target switcher, as settings.
                SettingDef::text("cargo.features", "Features", PAGE, "")
                    .help("The workspace's features to analyze with, separated by commas, or `all`.")
                    .section("Features and Target")
                    .per_project(),
                SettingDef::bool(
                    "cargo.no_default_features",
                    "Without default features",
                    PAGE,
                    false,
                )
                .section("Features and Target")
                .per_project(),
                // The profile switcher's (D-616).
                SettingDef::text("cargo.profile", "Profile", PAGE, "dev")
                    .help("The Cargo profile builds, runs and tests use unless a configuration names one (`--release`, `--profile`): `dev`, `release` or one of the workspace's own.")
                    .section("Profile")
                    .per_project(),
                // RustRover's test runner choice (D-626).
                SettingDef::choice(
                    "cargo.test_runner",
                    "Test runner",
                    PAGE,
                    &[("cargo", "Cargo test"), ("nextest", "cargo-nextest")],
                    "cargo",
                )
                .help("Runs Cargo configurations' tests with cargo-nextest (`cargo nextest run`), which must be installed. Doctests still run with Cargo.")
                .section("Testing")
                .per_project(),
                // Cargo projects attached and detached (D-753), RustRover's
                // Attach / Detach Cargo Project.
                SettingDef::text(ATTACHED, "Attached Cargo projects", PAGE, "")
                    .help("Cargo projects loaded besides the project's own: their `Cargo.toml` (or folder), relative to the project, separated by `;`. The Cargo window's + and a Cargo.toml's Attach Cargo Project add them.")
                    .section("Cargo Projects")
                    .per_project(),
                SettingDef::text(DETACHED, "Detached Cargo projects", PAGE, "")
                    .help("Cargo projects not loaded (the Cargo window's −): the project's own `Cargo.toml`, say.")
                    .section("Cargo Projects")
                    .per_project(),
                SettingDef::text("cargo.target", "Target", PAGE, "")
                    .help("The target triple to analyze for (`aarch64-apple-ios`, `wasm32-unknown-unknown`); empty: this machine's.")
                    .section("Features and Target")
                    .per_project(),
            ])
            .collect(),
            server_config: vec![ServerConfig {
                language: "rust",
                apply: configure,
            }],
            // intellij-rust's New UI icons (MIT; see icons/README.md).
            file_icons: vec![
                FileIcon {
                    names: vec!["Cargo.toml"],
                    extensions: vec![],
                    icon: icon(include_bytes!("../../../icons/cargo.svg")),
                },
                FileIcon {
                    names: vec!["Cargo.lock"],
                    extensions: vec![],
                    icon: icon(include_bytes!("../../../icons/cargoLock.svg")),
                },
            ],
            tool_windows: vec![ToolWindow {
                // RustRover's header: Sync, Expand All, Collapse All, then
                // Options and Hide (D-290).
                controls: oxide_workbench::Controls {
                    custom: vec![
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::refresh().clone(),
                            title: "Sync Cargo Project".into(),
                            action: SYNC,
                        },
                        // RustRover's + and − (D-753).
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::general_add().clone(),
                            title: "Attach Cargo Project".into(),
                            action: ATTACH,
                        },
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::general_remove().clone(),
                            title: "Detach Cargo Project".into(),
                            action: DETACH,
                        },
                        // RustRover's (D-619): Execute Cargo Command, then
                        // rustfmt and the external linter.
                        oxide_workbench::ToolControl {
                            icon: icon(include_bytes!("../../../icons/cargo.svg")),
                            title: "Execute Cargo Command".into(),
                            action: EXECUTE,
                        },
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::edit().clone(),
                            title: "Reformat Cargo Project with Rustfmt".into(),
                            action: fmt::FMT,
                        },
                        oxide_workbench::ToolControl {
                            icon: icon(include_bytes!("../../../icons/externalLinter.svg")),
                            title: "Run External Linter".into(),
                            action: LINT,
                        },
                        // intellij-rust's toggles (S19).
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::lock().clone(),
                            title: "Toggle Offline Mode".into(),
                            action: TOGGLE_OFFLINE,
                        },
                        oxide_workbench::ToolControl {
                            icon: oxide_ui::icons::rerun_automatically().clone(),
                            title: "Toggle External Linter on the Fly".into(),
                            action: TOGGLE_LINT_ON_FLY,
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
                id: "cargo".into(),
                title: "Cargo".into(),
                anchor: Anchor::Right,
                icon: Some(icon(include_bytes!("../../../icons/cargoToolWindow.svg"))),
                stripe_label: "Ca".into(),
                keys: None,
                open: false,
                title_widget: None,
                title_accessory: None,
                content: Box::new(move |tree: &mut WidgetTree, _| {
                    window::content(tree, shown.clone())
                }),
            }],
            actions: vec![
                (SYNC, "Sync Cargo Project".into(), None),
                (EXECUTE, "Execute Cargo Command".into(), None),
                (LINT, "Run External Linter".into(), None),
                (TOGGLE_OFFLINE, "Toggle Offline Mode".into(), None),
                (
                    TOGGLE_LINT_ON_FLY,
                    "Toggle External Linter on the Fly".into(),
                    None,
                ),
                (ATTACH, "Attach Cargo Project".into(), None),
                (DETACH, "Detach Cargo Project".into(), None),
                (
                    toolchain::INSTALL_RUSTUP,
                    "Install Rustup".into(),
                    None,
                ),
                (
                    toolchain::DOWNLOAD_STDLIB,
                    "Download Standard Library via Rustup".into(),
                    None,
                ),
                (
                    toolchain::UPDATE_TOOLCHAIN,
                    "Update Rust Toolchain".into(),
                    None,
                ),
                (
                    toolchain::IGNORE_UPDATE,
                    "Ignore This Toolchain Update".into(),
                    None,
                ),
                (
                    toolchain::ADD_RUST_SRC,
                    "Add rust-src to criticalup.toml".into(),
                    None,
                ),
                (fmt::FMT, "Reformat Cargo Project with Rustfmt".into(), None),
            ],
            tasks: vec![
                Box::new(CargoSync::new(root.to_path_buf(), view)),
                Box::new(fmt::CargoFmt::new(root.to_path_buf())),
                Box::new(toolchain::ToolchainTask::new(root.to_path_buf())),
            ],
            live_previews: Vec::new(),
            project_views: Vec::new(),
            // Features' checkboxes and the target switcher (D-602).
            gutter_toggles: vec![features::toggles(features_view.clone())],
            status_choices: vec![
                // The external linter (D-711).
                linter::status_choice(),
                profile_choice(root.to_path_buf()),
                features::target_choice(features_view),
            ],
            libraries: None,
            // Build ▸ Build Project (D-614): the workspace, all targets.
            build: Some({
                let root = root.to_path_buf();
                Rc::new(move |s: &Settings| {
                    Some(crate::run::project_build(&root, &s.text("cargo.profile")))
                })
            }),
            // Run Anything's Cargo commands (D-618): Cargo's own, then
            // the workspace's targets.
            run_anything: vec![oxide_workbench::profile::RunAnything {
                word: "cargo",
                suggestions: {
                    let view = anything_view;
                    Rc::new(move || anything_suggestions(&view))
                },
                configuration: crate::run::anything,
                action: Some(EXECUTE),
                // Cargo's commands, options and their values as typed
                // (D-639), intellij-rust's `CargoCommandCompletionProvider`.
                complete: {
                    let view = complete_view;
                    Some(Rc::new(move |typed: &str| {
                        let packages = view.packages.borrow();
                        let packages = packages
                            .as_ref()
                            .and_then(|r| r.as_ref().ok())
                            .map_or(&[][..], |p| p.as_slice());
                        let targets = view.targets.borrow().1.clone();
                        complete_cargo(typed, packages, &targets)
                    }))
                },
            }],
            // The Project tree's Run 'Test …' (D-621).
            tests_in: Some(crate::run::tests_in),
            // Run rustfmt before a commit (D-652).
            commit_checks: vec![fmt::commit_check()],
            // rustfmt with the Code Style's options, with Rust Glancer (D-1075).
            formatters: vec![fmt::formatter()],
            // The Problems window's Rustfmt tab (S23).
            problem_tabs: vec![fmt::problems_tab()],
            // The toolchain missing (D-754), a file in no Cargo project
            // (D-753) or in no module (D-752).
            editor_notices: vec![oxide_workbench::profile::EditorNotice {
                notice: Rc::new(move |file, settings| {
                    toolchain::notice(&notice_root, file, settings)
                        .or_else(|| project_notice(&notice_root, &notice_view, file))
                }),
                generation: Rc::new(move || {
                    generation_view
                        .notices_gen
                        .get()
                        .wrapping_add(generation_view.synced.get())
                        .wrapping_add(toolchain::generation())
                }),
            }],
            // New ▸ Cargo Crate (D-752).
            new_items: vec![new_crate::item()],
            // A Cargo.toml's Attach Cargo Project (D-753).
            file_actions: file_actions(),
            // The toolchain chosen, for everything run (D-754).
            run_env: Some(toolchain::run_env),
            // Its packages and dependencies, for agents (D-692).
            project_model: Some(model::project_model()),
            // Clippy's lints as inspections (D-710).
            inspections: vec![clippy::contribution(), cargo_toml::inspections()],
            // Cargo.toml's crates.io completion and navigation (D-720).
            // …and crates not yet depended on, in Rust code (S23).
            completions: vec![cargo_toml::completion(), crate_deps::completion()],
            paste_checks: vec![crate_deps::paste_check()],
            definitions: vec![cargo_toml::definitions()],
            services: Vec::new(),
        }
    }
}

/// Run Anything's Cargo suggestions (D-618): Cargo's commands, then each
/// member's binaries and examples to run, test targets to test and
/// benches, and its tests (`cargo test -p NAME`), as the last sync found
/// them.
fn anything_suggestions(view: &window::View) -> Vec<String> {
    let mut out: Vec<String> = crate::run::COMMANDS
        .iter()
        .map(|c| format!("cargo {c}"))
        .collect();
    if let Some(Ok(packages)) = view.packages.borrow().as_ref() {
        for p in packages {
            for t in &p.targets {
                let line = match t.kind.as_str() {
                    "bin" => format!("cargo run --package {} --bin {}", p.name, t.name),
                    "example" => format!("cargo run --package {} --example {}", p.name, t.name),
                    "test" => format!("cargo test --package {} --test {}", p.name, t.name),
                    "bench" => format!("cargo bench --package {} --bench {}", p.name, t.name),
                    _ => continue,
                };
                out.push(line);
            }
            out.push(format!("cargo test --package {}", p.name));
            // Its doctests alone (D-624), for a library.
            if p.targets
                .iter()
                .any(|t| ["lib", "rlib", "proc-macro"].contains(&t.kind.as_str()))
            {
                out.push(format!("cargo test --doc --package {}", p.name));
            }
        }
    }
    out
}

/// Run Anything's completion of a `cargo` line (D-639), as intellij-rust's
/// `RsRunAnythingProvider.getValues` with `RsCommandCompletionProvider`:
/// the words before the last space are the context, the last the prefix
/// (the popup filters by it); the context's completions follow it.
/// `cargo` (or its start) alone: every command. A command: its options
/// not given yet. An option that takes a value (`--bin`, `--example`,
/// `--test`, `--bench`, `--package`, `--manifest-path`, `--target`): the
/// workspace's values for it. Nothing after `--`.
pub fn complete_cargo(typed: &str, packages: &[Package], triples: &[String]) -> Vec<String> {
    const WORD: &str = "cargo";
    let typed = typed.trim_start();
    if !typed.starts_with(WORD) {
        // A start of the word: the commands.
        return if !typed.trim().is_empty() && WORD.starts_with(typed.trim()) {
            cargo_options::CARGO_COMMANDS
                .iter()
                .map(|(c, ..)| format!("{WORD} {c}"))
                .collect()
        } else {
            Vec::new()
        };
    }
    let rest = &typed[WORD.len()..];
    if !(rest.is_empty() || rest.starts_with(char::is_whitespace)) {
        return Vec::new();
    }
    // Kotlin's `substringBeforeLast(' ')`: all of it when there's none.
    let before_last = |s: &str| s.rfind(' ').map_or(s.to_string(), |i| s[..i].to_string());
    let context = before_last(rest);
    let prefix = before_last(typed);
    let args = oxide_workbench::run_configs::split_args(&context);
    if args.iter().any(|a| a == "--") {
        return Vec::new();
    }
    let Some(first) = args.first() else {
        return cargo_options::CARGO_COMMANDS
            .iter()
            .map(|(c, ..)| format!("{prefix} {c}"))
            .collect();
    };
    let Some((_, _, options)) = cargo_options::CARGO_COMMANDS
        .iter()
        .find(|(c, ..)| c == first)
    else {
        return Vec::new();
    };
    let targets = |kind: &str| -> Vec<String> {
        packages
            .iter()
            .flat_map(|p| p.targets.iter())
            .filter(|t| t.kind == kind)
            .map(|t| t.name.clone())
            .collect()
    };
    let last = args.last().map(String::as_str).unwrap_or("");
    let values: Option<Vec<String>> = match last.strip_prefix("--") {
        Some(name) if options.iter().any(|(o, _)| *o == name) => match name {
            "bin" => Some(targets("bin")),
            "example" => Some(targets("example")),
            "test" => Some(targets("test")),
            "bench" => Some(targets("bench")),
            "package" => Some(packages.iter().map(|p| p.name.clone()).collect()),
            "manifest-path" => Some(
                packages
                    .iter()
                    .map(|p| p.manifest.to_string_lossy().into_owned())
                    .collect(),
            ),
            "target" => Some(triples.to_vec()),
            _ => None,
        },
        _ => None,
    };
    let words: Vec<String> = match values {
        Some(v) => v,
        None => options
            .iter()
            .map(|(o, _)| format!("--{o}"))
            .filter(|o| !args.contains(o))
            .collect(),
    };
    words.into_iter().map(|w| format!("{prefix} {w}")).collect()
}

/// RustRover's profile switcher (D-616), in the status bar beside the
/// target's: `dev`, `release` and the workspace's own profiles (its
/// manifest's `[profile.NAME]`, read when the list opens).
fn profile_choice(root: PathBuf) -> oxide_workbench::profile::StatusChoice {
    let current = |s: &Settings| {
        let p = s.text("cargo.profile");
        let p = p.trim();
        if p.is_empty() {
            "dev".to_string()
        } else {
            p.to_string()
        }
    };
    oxide_workbench::profile::StatusChoice {
        label: Rc::new(move |s| format!("Profile: {}", current(s))),
        choices: Rc::new(move |s| {
            let mut names = vec!["dev".to_string(), "release".to_string()];
            if let Ok(text) = std::fs::read_to_string(root.join("Cargo.toml")) {
                names.extend(crate::run::custom_profiles(&text));
            }
            let set = current(s);
            if !names.contains(&set) {
                names.push(set.clone());
            }
            let at = names.iter().position(|n| *n == set);
            (names.iter().map(|n| (n.clone(), n.clone())).collect(), at)
        }),
        choose: Rc::new(|s, v| {
            s.set(
                "cargo.profile",
                Some(json!(v)),
                oxide_workbench::settings::Scope::Project,
            );
        }),
    }
}

/// The Cargo workspace `file` is in (the one rust-analyzer loads).
pub fn cargo_root(file: &Path) -> Option<PathBuf> {
    crate::workspace_root(file)
}

/// A package from `cargo metadata`.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub name: String,
    pub version: String,
    /// Its `Cargo.toml`.
    pub manifest: PathBuf,
    pub targets: Vec<Target>,
    /// What it depends on, normal ones first, then build, then dev, each
    /// by name (D-291).
    pub deps: Vec<Dependency>,
    /// Its features and what each turns on (D-602), `default` included.
    pub features: Vec<(String, Vec<String>)>,
}

/// A package's dependency as declared (D-291), with the version
/// `Cargo.lock` resolved it to, if that's known.
#[derive(Clone, Debug, PartialEq)]
pub struct Dependency {
    pub name: String,
    /// The version requirement, e.g. `^1.0`.
    pub req: String,
    /// `""` (normal), `"build"` or `"dev"`.
    pub kind: String,
    pub optional: bool,
    /// A path dependency's folder (a workspace member, usually).
    pub path: Option<PathBuf>,
    pub version: Option<String>,
}

/// A package's target: its kind (`bin`, `lib`, `test`…), name and source
/// file (D-290).
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub kind: String,
    pub name: String,
    pub src: PathBuf,
    /// Its `required-features` (D-638: added to a configuration's
    /// command when it's built or run).
    pub required_features: Vec<String>,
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
            manifest: p["manifest_path"].as_str().unwrap_or("").into(),
            features: p["features"]
                .as_object()
                .map(|f| {
                    f.iter()
                        .map(|(k, v)| {
                            let on = v
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(|x| x.as_str().map(str::to_string))
                                        .collect()
                                })
                                .unwrap_or_default();
                            (k.clone(), on)
                        })
                        .collect()
                })
                .unwrap_or_default(),
            deps: {
                let mut deps: Vec<Dependency> = p["dependencies"]
                    .as_array()
                    .map(|ds| {
                        ds.iter()
                            .map(|d| Dependency {
                                name: d["name"].as_str().unwrap_or("?").to_string(),
                                req: d["req"].as_str().unwrap_or("").to_string(),
                                kind: d["kind"].as_str().unwrap_or("").to_string(),
                                optional: d["optional"].as_bool().unwrap_or(false),
                                path: d["path"].as_str().map(PathBuf::from),
                                version: None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let rank = |k: &str| match k {
                    "" => 0,
                    "build" => 1,
                    _ => 2,
                };
                deps.sort_by(|a, b| (rank(&a.kind), &a.name).cmp(&(rank(&b.kind), &b.name)));
                deps
            },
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
                            Target {
                                kind: kind.to_string(),
                                name: t["name"].as_str().unwrap_or("").to_string(),
                                src: t["src_path"].as_str().unwrap_or("").into(),
                                required_features: t["required-features"]
                                    .as_array()
                                    .map(|a| {
                                        a.iter()
                                            .filter_map(|f| f.as_str().map(str::to_string))
                                            .collect()
                                    })
                                    .unwrap_or_default(),
                            }
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect();
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(packages)
}

/// `Cargo.lock`'s packages: each name's versions (D-291). Read line by
/// line (`[[package]]`, then `name = "…"` and `version = "…"`), so no TOML
/// parser is needed for the one thing wanted.
pub fn parse_lock(text: &str) -> std::collections::HashMap<String, Vec<String>> {
    let mut out: std::collections::HashMap<String, Vec<String>> = Default::default();
    let mut name: Option<String> = None;
    let value = |line: &str, key: &str| {
        let rest = line
            .strip_prefix(key)?
            .trim_start()
            .strip_prefix('=')?
            .trim();
        Some(rest.trim_matches('"').to_string())
    };
    for line in text.lines().map(str::trim) {
        if line == "[[package]]" {
            name = None;
        } else if let Some(n) = value(line, "name") {
            name = Some(n);
        } else if let (Some(v), Some(n)) = (value(line, "version"), &name) {
            out.entry(n.clone()).or_default().push(v);
        }
    }
    out
}

/// Each dependency's version as locked (D-291): the only one, else the
/// one whose leading numbers the requirement names (`^0.8` → `0.8.x`),
/// else none (its requirement is shown).
pub fn resolve_versions(
    packages: &mut [Package],
    lock: &std::collections::HashMap<String, Vec<String>>,
) {
    for p in packages {
        for d in &mut p.deps {
            let Some(versions) = lock.get(&d.name) else {
                continue;
            };
            d.version = match versions.as_slice() {
                [only] => Some(only.clone()),
                many => {
                    let want = d.req.trim_start_matches(['^', '~', '=', ' ']);
                    many.iter()
                        .filter(|v| {
                            !want.is_empty()
                                && (*v == want
                                    || v.starts_with(&format!("{want}."))
                                    || v.starts_with(want) && want.ends_with('.'))
                        })
                        .max_by(|a, b| version_key(a).cmp(&version_key(b)))
                        .cloned()
                }
            };
        }
    }
}

/// A version's numbers, for comparing (`1.10.0` after `1.9.3`).
fn version_key(v: &str) -> Vec<u64> {
    v.split(['.', '-', '+'])
        .map(|n| n.parse().unwrap_or(0))
        .collect()
}

/// What the sync's worker sends: build events as it goes, then the
/// packages (or why not).
enum SyncMsg {
    Event(BuildEvent),
    /// Each Cargo project's manifest and packages, or why not (D-753).
    Done(Vec<(PathBuf, Result<Vec<Package>, String>)>),
    /// This machine's target and those installed (D-602).
    Targets(String, Vec<String>),
}

/// Runs `cargo metadata` off the UI thread and fills the Cargo tool window.
/// The Cargo page in Settings (Languages & Frameworks).
const PAGE: &str = "Languages & Frameworks/Rust/Cargo";

/// The Cargo page's settings on the Rust server: checking on save (D-125,
/// D-160), features and the target (D-599). Rust Glancer takes them as its
/// `initializationOptions` (D-1071), rust-analyzer as its settings.
fn configure(s: &Settings, server: &mut oxide_workbench::language::LanguageServer) {
    if !crate::server::analyzer_chosen(s) {
        let linter = linter::Linter::from_settings(s);
        let options = glancer::glancer_options(
            &crate::list(&s.text("cargo.features")),
            s.bool("cargo.no_default_features"),
            &s.text("cargo.target"),
            linter.on_the_fly,
            linter.clippy,
            &linter.args,
            &linter.env,
        );
        let init = server.init_options.get_or_insert_with(|| json!({}));
        oxide_workbench::language::merge(init, &options);
        return;
    }
    // Features (a list or `all`) and the target (none: this machine's),
    // D-599.
    let features = crate::list(&s.text("cargo.features"));
    let features = if features.iter().any(|f| f == "all") {
        json!("all")
    } else {
        json!(features)
    };
    let target = s.text("cargo.target");
    let target = target.trim();
    oxide_workbench::language::merge(
        &mut server.settings,
        &linter::Linter::from_settings(s).server_settings(),
    );
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({
            "cargo": {
                "features": features,
                "noDefaultFeatures": s.bool("cargo.no_default_features"),
                "target": (!target.is_empty()).then_some(target),
            },
        }),
    );
}

struct CargoSync {
    /// Offline mode and the linter on the fly, as set (S19: the window's
    /// toggles switch them).
    offline: bool,
    lint_on_fly: bool,
    root: PathBuf,
    /// The Cargo window's state (D-290).
    view: Rc<window::View>,
    rx: Option<Receiver<SyncMsg>>,
    /// Build events not yet taken by the Build window (D-252).
    events: Vec<BuildEvent>,
    /// The sync under way stops when this is set (D-254).
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The linter's builds asked for (D-619), and the profile chosen.
    builds: Vec<oxide_workbench::builds::BuildCommand>,
    profile: String,
    /// The project's environment variables (D-751), for Cargo's commands.
    env: Vec<(String, String)>,
    /// Since it started: a change of environment syncs again.
    waker: Option<Waker>,
    /// The Cargo projects' manifests (D-753): the project's own, unless
    /// detached, then those attached.
    projects: Vec<PathBuf>,
    /// Settings it changes (D-753: attached and detached projects), and
    /// files it asks to choose.
    settings_out: Vec<(&'static str, serde_json::Value)>,
    choices: Vec<oxide_workbench::profile::ChooseFile>,
    /// The attached and detached settings' text, as last seen.
    attached: String,
    detached: String,
    /// A message for the status bar, once.
    status: Option<String>,
    /// The external linter's settings (D-711).
    linter: linter::Linter,
}

impl CargoSync {
    /// The window's toggles (S19): the settings switched (and saved).
    fn toggle(&mut self, action: &Action) -> bool {
        let (key, on, what) = if *action == TOGGLE_OFFLINE {
            (toolchain::OFFLINE, !self.offline, "Offline mode")
        } else if *action == TOGGLE_LINT_ON_FLY {
            (LINT_ON_FLY, !self.lint_on_fly, "External linter on the fly")
        } else {
            return false;
        };
        self.settings_out.push((key, serde_json::Value::Bool(on)));
        self.status = Some(format!("{what} {}", if on { "on" } else { "off" }));
        true
    }

    fn new(root: PathBuf, view: Rc<window::View>) -> Self {
        Self {
            offline: false,
            lint_on_fly: true,
            root,
            view,
            rx: None,
            events: Vec::new(),
            cancel: Default::default(),
            builds: Vec::new(),
            profile: String::new(),
            env: Vec::new(),
            waker: None,
            projects: Vec::new(),
            settings_out: Vec::new(),
            choices: Vec::new(),
            attached: String::new(),
            detached: String::new(),
            status: None,
            linter: Default::default(),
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
        let env = self.env.clone();
        let projects = self.projects.clone();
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
                            .envs(env.iter().cloned())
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
                // Each Cargo project (D-753): the project's own, then those
                // attached, each its own `cargo metadata`.
                let mut results: Vec<(PathBuf, Result<Vec<Package>, String>)> = Vec::new();
                for (i, manifest) in projects.iter().enumerate() {
                    let several = projects.len() > 1;
                    let manifest_arg = manifest.to_string_lossy().into_owned();
                    let mut args = vec!["metadata", "--format-version", "1", "--no-deps"];
                    // The project's own runs in its folder, as before;
                    // another names its manifest.
                    if *manifest != root.join("Cargo.toml") {
                        args.push("--manifest-path");
                        args.push(&manifest_arg);
                    }
                    let title = if several {
                        format!("Updating workspace info: {}", project_name(&root, manifest))
                    } else {
                        "Updating workspace info".to_string()
                    };
                    let metadata = step(2 + i as u32, &title, &args);
                    let stopped = cancel.load(std::sync::atomic::Ordering::Relaxed);
                    let result = match metadata {
                        _ if stopped => Err("stopped".into()),
                        Some(o) => {
                            let json = String::from_utf8_lossy(&o.stdout);
                            // Dependencies' locked versions (D-291): the
                            // lock next to the workspace's manifest.
                            let dir = manifest.parent().unwrap_or(&root).to_path_buf();
                            parse_metadata(&json).map(|mut packages| {
                                let lock = serde_json::from_str::<serde_json::Value>(&json)
                                    .ok()
                                    .and_then(|v| {
                                        v["workspace_root"].as_str().map(PathBuf::from)
                                    })
                                    .unwrap_or(dir)
                                    .join("Cargo.lock");
                                if let Ok(text) = std::fs::read_to_string(lock) {
                                    resolve_versions(&mut packages, &parse_lock(&text));
                                }
                                packages
                            })
                        }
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
                    results.push((manifest.clone(), result));
                    if stopped {
                        break;
                    }
                }
                let stopped = cancel.load(std::sync::atomic::Ordering::Relaxed);
                let result: Result<(), String> = if stopped {
                    Err("stopped".into())
                } else if projects.is_empty() {
                    send(BuildEvent::Output {
                        text: "No Cargo projects: attach one from the Cargo window or a Cargo.toml's menu\n".into(),
                        kind: OutputKind::Out,
                    });
                    Ok(())
                } else {
                    match results.iter().find_map(|(_, r)| r.as_ref().err()) {
                        Some(e) => Err(e.clone()),
                        None => Ok(()),
                    }
                };
                // The targets to analyse for (D-602): this machine's, and
                // those rustup has installed.
                if !stopped {
                    let (host, installed) = features::targets(&root);
                    let _ = tx.send(SyncMsg::Targets(host, installed));
                }
                send(BuildEvent::Finished {
                    ok: result.is_ok(),
                    message: result.as_ref().err().cloned(),
                });
                let _ = tx.send(SyncMsg::Done(results));
                waker.wake();
            })
            .expect("spawn cargo-sync");
        self.rx = Some(rx);
    }
}

impl CargoSync {
    /// Only the project's own Cargo project (the window shows its
    /// packages at the top, as before D-753).
    fn is_own_only(&self) -> bool {
        self.projects.len() == 1 && self.projects[0] == self.root.join("Cargo.toml")
    }

    /// Attach the project at `manifest` (D-753): out of the detached ones
    /// if it was there, else into the attached ones.
    fn attach(&mut self, manifest: &Path) {
        if manifest.file_name().is_none_or(|n| n != "Cargo.toml") || !manifest.is_file() {
            self.status = Some(format!("{} isn't a Cargo.toml", manifest.display()));
            return;
        }
        if self.projects.iter().any(|p| p == manifest) {
            self.status = Some("That Cargo project is attached already".into());
            return;
        }
        let rel = relative(&self.root, manifest);
        let detached = list(&self.detached);
        if detached.contains(&rel) {
            let rest: Vec<String> = detached.into_iter().filter(|d| *d != rel).collect();
            self.settings_out
                .push((DETACHED, serde_json::json!(rest.join(";"))));
        } else {
            let mut attached = list(&self.attached);
            attached.push(rel);
            self.settings_out
                .push((ATTACHED, serde_json::json!(attached.join(";"))));
        }
    }

    /// Detach the project at `manifest` (D-753): out of the attached
    /// ones, or (the project's own) into the detached ones.
    fn detach(&mut self, manifest: &Path) {
        let rel = relative(&self.root, manifest);
        let attached = list(&self.attached);
        if attached.contains(&rel) {
            let rest: Vec<String> = attached.into_iter().filter(|a| *a != rel).collect();
            self.settings_out
                .push((ATTACHED, serde_json::json!(rest.join(";"))));
        } else {
            let mut detached = list(&self.detached);
            if !detached.contains(&rel) {
                detached.push(rel);
            }
            self.settings_out
                .push((DETACHED, serde_json::json!(detached.join(";"))));
        }
    }
}

/// The notification over a Rust file in no Cargo project (D-753,
/// RustRover's "Attach Cargo.toml"), or in no module (D-752's "Attach
/// file to module").
fn project_notice(
    root: &Path,
    view: &window::View,
    file: &Path,
) -> Option<oxide_workbench::profile::Notice> {
    use oxide_workbench::profile::{Notice, NoticeLink};
    if file.extension().is_none_or(|e| e != "rs") || !file.starts_with(root) {
        return None;
    }
    // In a package the last sync found, or (before one) under a project.
    let projects = view.projects.borrow();
    let in_package = projects.iter().any(|(_, _, r)| {
        r.as_ref().is_ok_and(|ps| {
            ps.iter()
                .any(|p| p.manifest.parent().is_some_and(|d| file.starts_with(d)))
        })
    });
    let synced = !projects.is_empty();
    drop(projects);
    let nearest = file
        .ancestors()
        .skip(1)
        .take_while(|d| d.starts_with(root))
        .map(|d| d.join("Cargo.toml"))
        .find(|m| m.is_file());
    let manifests = view.manifests.borrow();
    let under_project = manifests
        .iter()
        .any(|m| m.parent().is_some_and(|d| file.starts_with(d)));
    let attached_nearest = nearest.as_ref().is_some_and(|n| manifests.contains(n));
    drop(manifests);
    let in_project = if synced { in_package } else { under_project };
    if !in_project && !attached_nearest {
        let link = match &nearest {
            Some(m) => NoticeLink::Action(Action(format!("{ATTACH_PREFIX}{}", m.display()).into())),
            None => NoticeLink::Action(ATTACH),
        };
        return Some(Notice {
            text: "This file isn't in an attached Cargo project: Cargo sync, the Cargo window and its runs don't see it.".into(),
            links: vec![(
                if nearest.is_some() {
                    "Attach Cargo.toml".into()
                } else {
                    "Attach Cargo.toml…".into()
                },
                link,
            )],
            warning: false,
        });
    }
    let parent = crate::new_items::unattached(file)?;
    let shown = parent.strip_prefix(root).map_or_else(
        |_| parent.display().to_string(),
        |p| p.display().to_string(),
    );
    Some(Notice {
        text: "This file isn't in the module tree, so it isn't analyzed.".into(),
        links: vec![(
            format!("Attach file to {shown}"),
            NoticeLink::Action(Action(
                format!("{ATTACH_FILE_PREFIX}{}", file.display()).into(),
            )),
        )],
        warning: false,
    })
}

/// The settings holding the attached and detached Cargo projects (D-753):
/// manifests, relative to the project where they're in it, separated by
/// `;`.
pub const ATTACHED: &str = "cargo.attached";
pub const DETACHED: &str = "cargo.detached";
/// The external linter on the fly's setting (D-619's page).
pub const LINT_ON_FLY: &str = "cargo.check_on_save";
/// The Cargo window's + and −, and a manifest's Attach Cargo Project.
pub const ATTACH: Action = Action::new("cargo.attachProject");
pub const DETACH: Action = Action::new("cargo.detachProject");
pub const ATTACH_PREFIX: &str = "cargo.attachProject:";

/// The Project view's rows (D-753, S22): a Cargo.toml's Attach Cargo
/// Project, and RustRover's Rust ▸ on Rust files and folders.
pub fn file_actions() -> Vec<oxide_workbench::profile::FileAction> {
    use oxide_workbench::profile::{FileAction, FileRun};
    let rust = |names: Vec<&'static str>, title, run| FileAction {
        names,
        title,
        prefix: "",
        submenu: Some("Rust"),
        run: Some(run),
    };
    vec![
        FileAction {
            names: vec!["Cargo.toml"],
            title: "Attach Cargo Project",
            prefix: ATTACH_PREFIX,
            submenu: None,
            run: None,
        },
        rust(
            vec!["*.rs"],
            "Reformat File with Rustfmt",
            FileRun::Reformat,
        ),
        rust(
            vec!["*.rs", "/", "Cargo.toml"],
            "Reformat Cargo Project with Rustfmt",
            FileRun::Action(fmt::FMT),
        ),
        rust(
            vec!["*.rs"],
            "Share in Playground",
            FileRun::Command(crate::playground::SHARE),
        ),
        rust(
            vec!["*.rs", "/", "Cargo.toml"],
            "Rust REPL",
            FileRun::Action(oxide_workbench::workbench_actions::OPEN_REPL),
        ),
    ]
}
/// The banner's Attach file to module (D-752).
pub const ATTACH_FILE_PREFIX: &str = "rust.attachFile:";

/// A `;`-separated list's entries.
fn list(text: &str) -> Vec<String> {
    text.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// `path` relative to `root` (with `/`), or whole if it's outside.
fn relative(root: &Path, path: &Path) -> String {
    match path.strip_prefix(root) {
        Ok(r) => r
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/"),
        Err(_) => path.display().to_string(),
    }
}

/// The Cargo projects of the project at `root` (D-753): its own
/// `Cargo.toml` unless detached, then the attached ones that exist, each
/// once.
pub fn cargo_projects(root: &Path, attached: &str, detached: &str) -> Vec<PathBuf> {
    let resolve = |p: &str| {
        let p = Path::new(p);
        let p = if p.is_absolute() {
            p.to_path_buf()
        } else {
            root.join(p)
        };
        if p.is_dir() { p.join("Cargo.toml") } else { p }
    };
    let detached: Vec<PathBuf> = list(detached).iter().map(|d| resolve(d)).collect();
    let mut out: Vec<PathBuf> = Vec::new();
    let own = root.join("Cargo.toml");
    if own.is_file() && !detached.contains(&own) {
        out.push(own);
    }
    for a in list(attached) {
        let m = resolve(&a);
        if m.is_file() && !detached.contains(&m) && !out.contains(&m) {
            out.push(m);
        }
    }
    out
}

/// A Cargo project's name in the window: its folder's, relative to the
/// project where that's needed (`tools/gen`).
pub fn project_name(root: &Path, manifest: &Path) -> String {
    let dir = manifest.parent().unwrap_or(root);
    if dir == root {
        return root
            .file_name()
            .map_or_else(|| "project".into(), |n| n.to_string_lossy().into_owned());
    }
    match dir.strip_prefix(root) {
        Ok(r) => relative(root, &root.join(r)),
        Err(_) => dir.file_name().map_or_else(
            || dir.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
    }
}

impl BackgroundTask for CargoSync {
    fn start(&mut self, waker: Waker) {
        self.waker = Some(waker.clone());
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
                SyncMsg::Targets(host, installed) => {
                    *self.view.targets.borrow_mut() = (host, installed);
                }
            }
        }
        // Packages (or why not) into the Cargo window, which rebuilds when
        // they or its filter change. Nothing for the status bar: the sync
        // reports in the Build window (D-252).
        if let Some(results) = result {
            // Every project's packages together (Run Anything, features),
            // and each project's own for the window (D-753). With one
            // project, its failure is the sync's.
            let r: Result<Vec<Package>, String> = match results.as_slice() {
                [(_, Err(e))] => Err(e.clone()),
                _ => Ok(results
                    .iter()
                    .filter_map(|(_, r)| r.as_ref().ok())
                    .flatten()
                    .cloned()
                    .collect()),
            };
            *self.view.projects.borrow_mut() = results
                .into_iter()
                .map(|(m, r)| (project_name(&self.root, &m), m, r))
                .collect();
            self.view.own_only.set(self.is_own_only());
            self.view.no_projects.set(self.projects.is_empty());
            // Targets' required features, for the configurations' commands
            // (D-638).
            if let Ok(packages) = &r {
                crate::run::set_workspace(
                    &self.root,
                    packages
                        .iter()
                        .map(|p| crate::run::WorkspacePackage {
                            name: p.name.clone(),
                            dir: p
                                .manifest
                                .parent()
                                .map(Path::to_path_buf)
                                .unwrap_or_default(),
                            targets: p
                                .targets
                                .iter()
                                .map(|t| {
                                    (t.kind.clone(), t.name.clone(), t.required_features.clone())
                                })
                                .collect(),
                        })
                        .collect(),
                );
            }
            *self.view.packages.borrow_mut() = Some(r);
            self.view.dirty.set(true);
            self.view.synced.set(self.view.synced.get() + 1);
        }
        // The window's Detach Cargo Project (D-753): the selected
        // project.
        if self.view.detach_asked.take() {
            let manifest = window::selected_project(tree, &self.view);
            match manifest {
                Some(m) => self.detach(&m),
                None => self.status = Some("Select a Cargo project to detach".into()),
            }
        }
        let asked = self.view.detach.borrow_mut().take();
        if let Some(m) = asked {
            self.detach(&m);
        }
        window::sync(tree, &self.view);
        window::poll_menu(tree, &self.view);
        self.status.take()
    }

    /// Project settings changed by the window (D-753).
    fn take_settings(&mut self) -> Vec<(&'static str, serde_json::Value)> {
        std::mem::take(&mut self.settings_out)
    }

    /// A `Cargo.toml` to attach, asked for by the window's + (D-753).
    fn take_file_choices(&mut self) -> Vec<oxide_workbench::profile::ChooseFile> {
        std::mem::take(&mut self.choices)
    }

    /// Targets double-clicked in the Cargo window (D-290).
    fn diagrams(&self, file: Option<&Path>) -> Vec<oxide_workbench::diagrams::DiagramKind> {
        match &*self.view.packages.borrow() {
            Some(Ok(p)) => diagrams::kinds(p, file),
            _ => Vec::new(),
        }
    }

    fn diagram(
        &mut self,
        id: &str,
        file: Option<&Path>,
    ) -> Result<oxide_workbench::diagrams::Graph, String> {
        match &*self.view.packages.borrow() {
            Some(Ok(p)) => diagrams::graph(id, p, file),
            Some(Err(e)) => Err(e.clone()),
            None => Err("the Cargo project hasn't been synced yet".into()),
        }
    }

    fn take_opens(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut *self.view.opens.borrow_mut())
    }

    /// Targets run from the Cargo window (D-619).
    fn take_runs(&mut self) -> Vec<oxide_workbench::profile::RunRequest> {
        std::mem::take(&mut *self.view.runs.borrow_mut())
    }

    /// Targets debugged or edited from the Cargo window's menu (D-640).
    fn take_run_asks(
        &mut self,
    ) -> Vec<(
        oxide_workbench::profile::RunRequest,
        oxide_workbench::profile::RunAsk,
    )> {
        std::mem::take(&mut *self.view.asks.borrow_mut())
    }

    /// The linter's builds (D-619).
    fn take_builds(&mut self) -> Vec<oxide_workbench::builds::BuildCommand> {
        std::mem::take(&mut self.builds)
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
        self.offline = settings.bool(toolchain::OFFLINE);
        self.lint_on_fly = settings.bool(LINT_ON_FLY);
        // The toolchain chosen (D-754), then the project's variables.
        let mut env = toolchain::run_env(settings);
        env.extend(oxide_workbench::settings::project_env(settings));
        // The projects attached and detached (D-753).
        self.attached = settings.text(ATTACHED);
        self.detached = settings.text(DETACHED);
        let projects = cargo_projects(&self.root, &self.attached, &self.detached);
        *self.view.manifests.borrow_mut() = projects.clone();
        if env != self.env || projects != self.projects {
            self.env = env;
            self.projects = projects;
            self.view.notices_gen.set(self.view.notices_gen.get() + 1);
            if let Some(w) = self.waker.clone() {
                self.spawn(w);
            }
        }
        // The profile switcher (D-616) for the configurations' commands.
        self.profile = settings.text("cargo.profile");
        self.linter = linter::Linter::from_settings(settings);
        crate::run::set_profile(&self.root, &self.profile);
        // The test runner (D-626).
        crate::run::set_test_runner(&self.root, settings.text("cargo.test_runner") == "nextest");
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        if self.toggle(action) {
            return true;
        }
        if *action == SYNC {
            self.spawn(waker.clone());
            return true;
        }
        // Attach and Detach Cargo Project (D-753): the window's + asks for
        // a manifest; a manifest's path attaches it.
        if *action == ATTACH {
            self.choices.push(oxide_workbench::profile::ChooseFile {
                title: "Attach".into(),
                extensions: vec!["toml"],
                prefix: ATTACH_PREFIX.into(),
            });
            waker.wake();
            return true;
        }
        if let Some(path) = action.as_str().strip_prefix(ATTACH_PREFIX) {
            let path = PathBuf::from(path);
            let manifest = if path.is_dir() {
                path.join("Cargo.toml")
            } else {
                path
            };
            self.attach(&manifest);
            waker.wake();
            return true;
        }
        if *action == DETACH {
            self.view.detach_asked.set(true);
            waker.wake();
            return true;
        }
        // A file into its module (D-752's banner).
        if let Some(path) = action.as_str().strip_prefix(ATTACH_FILE_PREFIX) {
            if let Err(e) = crate::new_items::attach_file(Path::new(path)) {
                self.status = Some(e);
            }
            self.view.notices_gen.set(self.view.notices_gen.get() + 1);
            waker.wake();
            return true;
        }
        if *action == LINT {
            self.builds.push(crate::run::lint_build(
                &self.root,
                &self.profile,
                &self.linter,
            ));
            waker.wake();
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

/// A package's folders (D-382): beside its manifest, `src` and `examples`
/// are sources, `tests` and `benches` test sources.
fn folder_kind(name: &str, siblings: &[&str]) -> Option<oxide_ui::tree::FolderKind> {
    use oxide_ui::tree::FolderKind;
    if !siblings.contains(&"Cargo.toml") {
        return None;
    }
    match name {
        "src" | "examples" => Some(FolderKind::Sources),
        "tests" | "benches" => Some(FolderKind::TestSources),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::language::Language;

    /// Run Anything's Cargo completion (D-639), as intellij-rust's:
    /// commands, then options not given yet, then an option's values.
    #[test]
    fn cargo_lines_complete_as_typed() {
        let t = |kind: &str, name: &str| Target {
            kind: kind.into(),
            name: name.into(),
            src: PathBuf::new(),
            required_features: Vec::new(),
        };
        let packages = vec![Package {
            name: "app".into(),
            version: "0.1.0".into(),
            manifest: "/w/Cargo.toml".into(),
            targets: vec![t("bin", "serve"), t("bin", "cli"), t("example", "demo")],
            deps: Vec::new(),
            features: Vec::new(),
        }];
        let c = |s: &str| complete_cargo(s, &packages, &["wasm32-unknown-unknown".into()]);
        let all = c("cargo");
        assert!(all.contains(&"cargo run".to_string()) && all.contains(&"cargo build".to_string()));
        assert_eq!(c("car"), all, "a start of the word");
        assert_eq!(c("cargo ru"), all, "the popup filters by the prefix");
        let run = c("cargo run --");
        assert!(run.contains(&"cargo run --release".to_string()));
        assert!(run.contains(&"cargo run --bin".to_string()));
        assert!(
            !c("cargo run --release --").contains(&"cargo run --release --release".to_string()),
            "not twice"
        );
        assert_eq!(
            c("cargo run --bin "),
            ["cargo run --bin serve", "cargo run --bin cli"]
        );
        assert_eq!(c("cargo run --example d"), ["cargo run --example demo"]);
        assert_eq!(c("cargo build --package "), ["cargo build --package app"]);
        assert_eq!(
            c("cargo build --target "),
            ["cargo build --target wasm32-unknown-unknown"]
        );
        assert!(c("cargo run -- ").is_empty(), "the program's arguments");
        assert!(c("cargo nosuch ").is_empty());
        assert!(c("cargox").is_empty() && c("ls").is_empty());
    }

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
        let lang = crate::Rust.contributions();
        let mut settings = oxide_workbench::settings::Settings::default();
        settings.declare(c.settings.clone());
        settings.declare(lang.settings);
        // The app's order: the language's configuration, then the
        // profile's over it.
        let mut configs = lang.server_config;
        configs.extend(c.server_config);
        use oxide_workbench::settings::Scope;
        // Rust Glancer by default (D-1071): the same settings as its
        // initialization options.
        let servers =
            oxide_workbench::language::configured(&lang.language_servers, &configs, &settings);
        let init = servers[0]
            .init_options
            .clone()
            .expect("Rust Glancer's options");
        assert_eq!(servers[0].args, ["lsp"]);
        assert_eq!(init["diagnostics"]["onSave"], true);
        assert_eq!(init["diagnostics"]["command"], "clippy");
        assert_eq!(init["diagnostics"]["cargoArguments"][0], "--workspace");
        assert_eq!(init["cargo"]["allFeatures"], false);
        assert_eq!(init["cargo"]["features"], json!([]));
        assert!(init["cargo"].get("target").is_none());
        assert_eq!(init["cfg"]["test"], true, "the language's own options kept");
        assert!(servers[0].settings.is_null(), "none of rust-analyzer's");
        settings.set("cargo.features", Some(json!("all")), Scope::Project);
        let init =
            oxide_workbench::language::configured(&lang.language_servers, &configs, &settings)
                .remove(0)
                .init_options
                .unwrap();
        assert_eq!(init["cargo"]["allFeatures"], true);
        settings.set("cargo.features", None, Scope::Project);
        // rust-analyzer when chosen: its settings.
        settings.set(
            crate::server::SERVER,
            Some(json!(crate::server::ANALYZER)),
            Scope::Global,
        );
        let servers =
            oxide_workbench::language::configured(&lang.language_servers, &configs, &settings);
        assert_eq!(servers[0].command, "rust-analyzer");
        assert!(servers[0].init_options.is_none());
        assert_eq!(servers[0].settings["checkOnSave"], true);
        assert_eq!(servers[0].settings["check"]["command"], "clippy");
        assert_eq!(servers[0].settings["cachePriming"]["enable"], true);
        // Features and the target (D-599): none, then a list, `all`, a
        // target.
        assert_eq!(servers[0].settings["cargo"]["features"], json!([]));
        assert_eq!(servers[0].settings["cargo"]["noDefaultFeatures"], false);
        assert!(servers[0].settings["cargo"]["target"].is_null());
        settings.set(
            "cargo.features",
            Some(json!("serde, tokio")),
            Scope::Project,
        );
        settings.set(
            "cargo.target",
            Some(json!(" wasm32-unknown-unknown ")),
            Scope::Project,
        );
        let configured = |s: &oxide_workbench::settings::Settings| {
            oxide_workbench::language::configured(&lang.language_servers, &configs, s)
        };
        let v = configured(&settings).remove(0).settings;
        assert_eq!(v["cargo"]["features"], json!(["serde", "tokio"]));
        assert_eq!(v["cargo"]["target"], "wasm32-unknown-unknown");
        settings.set("cargo.features", Some(json!("all")), Scope::Project);
        assert_eq!(
            configured(&settings)[0].settings["cargo"]["features"],
            "all"
        );
    }

    /// Attached and detached Cargo projects (D-753): the project's own
    /// unless detached, then those attached that exist; attaching and
    /// detaching write the settings.
    #[test]
    fn projects_attach_and_detach() {
        let root = std::env::temp_dir().join(format!(
            "oxide-cargo-projects-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("tools/gen")).unwrap();
        std::fs::write(root.join("Cargo.toml"), "[package]\nname = \"a\"\n").unwrap();
        std::fs::write(
            root.join("tools/gen/Cargo.toml"),
            "[package]\nname = \"g\"\n",
        )
        .unwrap();
        let own = root.join("Cargo.toml");
        let gen_manifest = root.join("tools/gen/Cargo.toml");
        assert_eq!(cargo_projects(&root, "", ""), vec![own.clone()]);
        assert_eq!(
            cargo_projects(&root, "tools/gen; missing/Cargo.toml", ""),
            vec![own.clone(), gen_manifest.clone()]
        );
        assert_eq!(
            cargo_projects(&root, "tools/gen/Cargo.toml", "Cargo.toml"),
            vec![gen_manifest.clone()]
        );
        assert_eq!(project_name(&root, &gen_manifest), "tools/gen");
        let mut sync = CargoSync::new(root.clone(), Rc::default());
        // The window's toggles (S19): the settings switched.
        assert!(sync.toggle(&TOGGLE_OFFLINE));
        assert!(sync.toggle(&TOGGLE_LINT_ON_FLY));
        assert_eq!(
            sync.settings_out,
            vec![
                (toolchain::OFFLINE, serde_json::json!(true)),
                (LINT_ON_FLY, serde_json::json!(false))
            ]
        );
        sync.settings_out.clear();
        sync.projects = cargo_projects(&root, "", "");
        sync.attach(&gen_manifest);
        assert_eq!(
            sync.settings_out,
            vec![(ATTACHED, serde_json::json!("tools/gen/Cargo.toml"))]
        );
        sync.settings_out.clear();
        sync.attach(&own);
        assert!(sync.settings_out.is_empty(), "attached already");
        sync.detach(&own);
        assert_eq!(
            sync.settings_out,
            vec![(DETACHED, serde_json::json!("Cargo.toml"))]
        );
        // Attaching the detached one takes it out of the detached.
        sync.settings_out.clear();
        sync.detached = "Cargo.toml".into();
        sync.projects.clear();
        sync.attach(&own);
        assert_eq!(sync.settings_out, vec![(DETACHED, serde_json::json!(""))]);
        sync.settings_out.clear();
        sync.attached = "tools/gen/Cargo.toml".into();
        sync.detach(&gen_manifest);
        assert_eq!(sync.settings_out, vec![(ATTACHED, serde_json::json!(""))]);
        let _ = std::fs::remove_dir_all(&root);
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
            {"name":"axum-service","version":"0.1.0","targets":[{"kind":["bin"],"name":"axum-service","src_path":"/w/src/main.rs"}]}
        ]}"#;
        let p = parse_metadata(json).unwrap();
        assert_eq!(p[0].name, "axum-service", "sorted");
        assert_eq!(
            p[0].targets,
            [Target {
                kind: "bin".into(),
                name: "axum-service".into(),
                src: "/w/src/main.rs".into(),
                required_features: Vec::new(),
            }]
        );
        assert!(parse_metadata("not json").is_err());
    }

    /// Dependencies come with their kind and path, normal ones first; the
    /// lock gives their versions, the one the requirement names when it
    /// has several (D-291).
    #[test]
    fn dependencies_and_their_locked_versions() {
        let json = r#"{"packages":[{"name":"app","version":"0.1.0","targets":[],"dependencies":[
            {"name":"rand","req":"^0.8","kind":null,"optional":false},
            {"name":"insta","req":"^1","kind":"dev","optional":false},
            {"name":"cc","req":"^1.2","kind":"build","optional":true},
            {"name":"core","req":"*","kind":null,"optional":false,"path":"/w/core"},
            {"name":"anyhow","req":"^1","kind":null,"optional":false}
        ]}]}"#;
        let mut p = parse_metadata(json).unwrap();
        let names: Vec<&str> = p[0].deps.iter().map(|d| d.name.as_str()).collect();
        assert_eq!(names, ["anyhow", "core", "rand", "cc", "insta"]);
        assert_eq!(p[0].deps[1].path, Some("/w/core".into()));
        assert!(p[0].deps[3].optional);
        let lock = parse_lock(concat!(
            "version = 4\n\n",
            "[[package]]\nname = \"anyhow\"\nversion = \"1.0.98\"\n\n",
            "[[package]]\nname = \"rand\"\nversion = \"0.7.3\"\n\n",
            "[[package]]\nname = \"rand\"\nversion = \"0.8.5\"\n\n",
            "[[package]]\nname = \"insta\"\nversion = \"1.43.1\"\n",
            "dependencies = [\n \"console\",\n]\n",
        ));
        assert_eq!(lock["rand"], ["0.7.3", "0.8.5"]);
        assert!(!lock.contains_key("version"));
        resolve_versions(&mut p, &lock);
        let v = |i: usize| p[0].deps[i].version.as_deref();
        assert_eq!(v(0), Some("1.0.98"));
        assert_eq!(v(2), Some("0.8.5"), "the one ^0.8 names");
        assert_eq!(v(4), Some("1.43.1"));
        assert_eq!(v(1), None, "not in the lock");
    }
}
