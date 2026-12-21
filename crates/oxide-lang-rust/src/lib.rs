//! The Rust language (ADR 0006): what OxIDE knows about Rust, whatever
//! builds it. Contributes:
//! - the tree-sitter grammar with OxIDE's curated queries (D-077), its
//!   sticky-header scopes (D-141) and breadcrumb symbols (D-143);
//! - the `.rs` file icon;
//! - rust-analyzer as the language server (D-065), rooted at the
//!   workspace it would load, with rust-analyzer's semantic token types;
//! - runnables: `fn main`, tests and test modules (D-142);
//! - its trait hierarchy, for the gutter's implements / implemented
//!   markers (D-482);
//! - symbol icons for breadcrumbs (D-145);
//! - live templates: intellij-rust's, their contexts and functions
//!   (D-627).
//!
//! Cargo (sync, the tool window, run commands, Clippy on save) is the
//! Rust profile's (`oxide-lang-rust`'s tooling (`src/tooling/rust`)).

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod tooling;

pub mod endpoints;
pub mod hierarchy;
pub mod highlight;
pub mod inspections;
pub mod live_templates;
pub mod modules;
pub mod new_items;
pub mod playground;
pub mod refactor;
pub mod requests;
pub mod run;
pub mod runnables;
pub mod server;
pub mod templates;
pub mod typing;
pub mod unused_imports;

use std::path::{Path, PathBuf};

use oxide_editor::Highlighter;
use oxide_workbench::language::{
    CommentContribution, DebugAdapter, FileIcon, GrammarContribution, Language,
    LanguageContributions, LanguageServer, RunnablesContribution, ServerConfig, SymbolIcons,
    standard_semantic_capture,
};
use oxide_workbench::settings::{SettingDef, Settings};
use serde_json::json;

pub struct Rust;

impl Language for Rust {
    fn profiles(&self) -> Vec<Box<dyn oxide_workbench::profile::LanguageProfile>> {
        vec![
            Box::new(tooling::rust::RustProfile),
            Box::new(tooling::anchor::AnchorProfile),
        ]
    }

    fn id(&self) -> &'static str {
        "rust"
    }

    fn name(&self) -> &'static str {
        "Rust"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // Share in Playground (S21).
            commands: vec![playground::commands()],
            // Cargo's and rustup's commands, for the Terminal's completion
            // (S12).
            shell_commands: tooling::shell::commands(),
            // rust-analyzer's own requests (D-595).
            server_requests: requests::requests(),
            // Change Signature's reading of functions and calls (D-603).
            signatures: vec![oxide_workbench::language::SignatureContribution {
                extensions: vec!["rs"],
                target: refactor::change_signature::target,
                read: refactor::change_signature::read,
                validate: refactor::change_signature::validate,
                signature: refactor::change_signature::signature,
                conflicts: refactor::change_signature::conflicts,
                change: refactor::change_signature::change,
                types: Some(refactor::change_signature::type_candidates),
                introduce: None,
            }],
            // Move (F6, D-604).
            moves: vec![oxide_workbench::language::MoveContribution {
                extensions: vec!["rs"],
                items_at: refactor::move_items::items_at,
                items_in: refactor::move_items::nodes,
                name_at: refactor::move_items::name_at,
                new_target: refactor::move_items::new_target,
                plan: refactor::move_items::plan_request,
                // Files and folders in the Project tool window (D-612).
                files_title: "Move (Rust)",
                files_start: refactor::move_files::start,
                plan_files: refactor::move_files::plan,
                // `#[path]` and `include*!` follow any other move (D-649).
                file_refs: Some(refactor::move_files::file_refs_after),
            }],
            // rust-analyzer has no organize imports; its quick fix over
            // the whole file removes the unused ones (D-593).
            imports: vec![oxide_workbench::language::ImportsContribution {
                extensions: vec!["rs"],
                title: "Remove all unused imports",
                // Its auto_import assist (D-601): "Import `std::…::HashSet`".
                add: &["Import `"],
                unresolved_codes: &[],
                // Rust Glancer has no such fix: the compiler's warnings
                // say which, and they're taken out here (D-1076).
                unused: Some(oxide_workbench::language::UnusedImports {
                    codes: &["unused_imports"],
                    remove: unused_imports::removals,
                }),
            }],
            // The colour scheme editor's preview (D-592).
            scheme_demos: vec![oxide_workbench::language::SchemeDemo {
                language: "rust",
                title: "Rust",
                text: include_str!("../demo/scheme.rs"),
            }],
            // How statements end, for Complete Current Statement (D-587).
            statements: vec![oxide_workbench::language::StatementsContribution {
                extensions: vec!["rs"],
                end: Some(';'),
                blocks: vec![
                    "if", "else", "while", "for", "loop", "match", "fn", "impl", "struct", "enum",
                    "trait", "mod", "unsafe",
                ],
            }],
            // New ▸ Rust File and Rust Module, attached to their module
            // (D-752; D-426's plain Rust File before).
            new_files: Vec::new(),
            new_items: new_items::items(),
            grammars: vec![GrammarContribution {
                names: vec!["rust", "rs"],
                extensions: vec!["rs"],
                make: std::sync::Arc::new(rust_grammar),
            }],
            highlighters: Vec::new(),
            previews: Vec::new(),
            shader_previews: Vec::new(),
            project_templates: crate::templates::all(),
            // intellij-rust's live templates, and OxIDE's few (D-627).
            live_templates: vec![live_templates::contribution()],
            diagrams: Vec::new(),
            tables: Vec::new(),
            outlines: Vec::new(),
            file_types: Vec::new(),
            fetcher: None,
            // Enter in a string literal (S19).
            keys: vec![oxide_workbench::language::KeysContribution {
                extensions: vec!["rs"],
                make: typing::keys,
            }],
            text_tables: Vec::new(),
            // Its live templates (D-627).
            docs: vec![oxide_workbench::docs::page(
                "rust-live-templates",
                include_str!("../docs/rust-live-templates.md"),
            ).with_screenshots(crate::doc_shots::SCREENSHOTS)],
            // Run with Coverage's tools (S14): cargo-llvm-cov, from its
            // releases, and rustup's llvm-tools-preview, which it needs.
            components: vec![
                oxide_workbench::components::Component {
                    id: "llvm-tools-preview",
                    name: "llvm-tools-preview",
                    description: "LLVM's coverage tools for Rust's toolchain (rustup's component)",
                    language: "Rust",
                    command: "llvm-profdata",
                    source: oxide_workbench::components::Source::Command {
                        program: "rustup",
                        args: vec!["component", "add", "llvm-tools-preview"],
                        env: Vec::new(),
                    },
                    home: "https://rust-lang.github.io/rustup/concepts/components.html",
                    kind: oxide_workbench::components::Kind::Tool,
                    locate: Some(llvm_tools),
                    ..Default::default()
                },
                oxide_workbench::components::Component {
                    id: "cargo-llvm-cov",
                    name: "cargo-llvm-cov",
                    description: "Code coverage for Cargo (Run with Coverage)",
                    language: "Rust",
                    command: "cargo-llvm-cov",
                    source: oxide_workbench::components::Source::GitHub {
                        repo: "taiki-e/cargo-llvm-cov",
                        assets: llvm_cov_assets(),
                    },
                    home: "https://github.com/taiki-e/cargo-llvm-cov",
                    kind: oxide_workbench::components::Kind::Tool,
                    requires: vec!["llvm-tools-preview"],
                    search: vec!["~/.cargo/bin"],
                    ..Default::default()
                },
            ],
            comments: vec![CommentContribution {
                extensions: vec!["rs"],
                line: Some("//"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            // The usual pairs (D-583): no `'`, which starts lifetimes as
            // often as chars; raw strings pair their `#`s.
            pairs: vec![
                oxide_workbench::language::PairsContribution::quotes(vec!["rs"], &['"'])
                    .with_typed(std::sync::Arc::new(typing::typed)),
            ],
            // intellij-rust's New UI icon (MIT; see icons/README.md).
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: vec!["rs"],
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/rustFile.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            // Rust Glancer, or rust-analyzer when chosen (D-1071):
            // `configure` switches it.
            language_servers: vec![server::glancer(semantic_capture)],
            // Axum's endpoints, their handlers' gutter marks and nested
            // routes' whole paths (D-914).
            // Axum's endpoints (D-914), and docs.rs beside Cargo.toml's
            // dependencies (S19).
            gutter_links: vec![
                endpoints::gutter_links(),
                crate::tooling::rust::cargo_toml::gutter_links(),
            ],
            endpoints: vec![endpoints::endpoints()],
            endpoint_actions: Vec::new(),
            inlays: vec![endpoints::inlay_hints()],
            editor_toolbars: Vec::new(),
            pastes: Vec::new(),
            drops: Vec::new(),
            fragments: Vec::new(),
            postfix: Vec::new(),
            file_status: Vec::new(),
            rename_files: Vec::new(),
            runnables: vec![RunnablesContribution {
                language: "rust",
                extensions: vec!["rs"],
                find: std::sync::Arc::new(runnables::find),
            }],
            // rust-analyzer's assists are its ⌥Enter intentions (D-504);
            // OxIDE's Surround With and Unwrap (D-512).
            intentions: intentions(),
            // rust-analyzer's assists, described (S23).
            intention_catalogue: assist_catalogue(),
            abbreviations: Vec::new(),
            // Its lints and rust-analyzer's diagnostics as inspections (D-710).
            inspections: vec![inspections::contribution()],
            // rust-analyzer's declaration goes from an impl's item to the
            // trait's (D-482); implementation, down.
            hierarchy: vec![oxide_workbench::language::HierarchyContribution {
                extensions: vec!["rs"],
                find: hierarchy::finder(),
                has_default: Some(std::sync::Arc::new(hierarchy::has_default)),
                up: oxide_workbench::language::UpStrategy::Declaration,
                down: oxide_workbench::language::DownStrategy::Implementation,
            }],
            symbol_icons: vec![SymbolIcons {
                grammar: "Rust",
                icon: symbol_icon,
            }],
            // Its settings page (D-160).
            settings: vec![
                // The toolchain's (D-754) are the Cargo profile's (D-758):
                // finding it runs rustc and rustup in the project, which
                // its `rust-toolchain.toml` chooses.
                // Rust Glancer or rust-analyzer (D-1071).
                SettingDef::choice(
                    server::SERVER,
                    "Language server",
                    PAGE,
                    &[
                        (server::GLANCER, "Rust Glancer"),
                        (server::ANALYZER, "rust-analyzer"),
                    ],
                    server::GLANCER,
                )
                .help("Rust Glancer keeps its index on disk and uses far less memory, but is younger and does less: it doesn't expand macros, run build scripts or infer every type. rust-analyzer is complete and holds the project in memory (gigabytes on a large one). The server restarts when it changes.")
                .section("Language Server"),
                SettingDef::text(server::GLANCER_PATH, "Rust Glancer executable", PAGE, "")
                    .help("A name on the PATH or a full path. Empty: `rust-glancer` where programs are installed (the PATH, ~/.cargo/bin), else OxIDE downloads Rust Glancer 0.5.3 from its GitHub release, asking first.")
                    .section("Language Server"),
                SettingDef::text(
                    "rust.server.path",
                    "rust-analyzer executable",
                    PAGE,
                    "rust-analyzer",
                )
                .help("A name on the PATH or a full path; the server restarts when it changes.")
                .section("Language Server"),
                SettingDef::bool("rust.inlay.types", "Type hints", PAGE, true)
                    .section("Inlay Hints"),
                SettingDef::bool("rust.inlay.parameters", "Parameter name hints", PAGE, true)
                    .section("Inlay Hints"),
                SettingDef::bool("rust.inlay.chaining", "Method chain hints", PAGE, true)
                    .section("Inlay Hints"),
                // rust-analyzer's other hints (S19), off at first as there.
                SettingDef::choice(
                    "rust.inlay.closure_returns",
                    "Closure return type hints",
                    PAGE,
                    &[("never", "Never"), ("with_block", "With a block body"), ("always", "Always")],
                    "never",
                )
                .section("Inlay Hints"),
                SettingDef::choice(
                    "rust.inlay.lifetimes",
                    "Elided lifetime hints",
                    PAGE,
                    &[("never", "Never"), ("skip_trivial", "Skip trivial ones"), ("always", "Always")],
                    "never",
                )
                .section("Inlay Hints"),
                SettingDef::choice(
                    "rust.inlay.adjustments",
                    "Reborrow and adjustment hints",
                    PAGE,
                    &[("never", "Never"), ("reborrow", "Reborrows only"), ("always", "Always")],
                    "never",
                )
                .help("The implicit `&*`, derefs and coercions rust-analyzer sees in an expression.")
                .section("Inlay Hints"),
                SettingDef::bool("rust.inlay.binding_modes", "Binding mode hints", PAGE, false)
                    .help("`ref` and `&` on bindings that pattern matching makes references.")
                    .section("Inlay Hints"),
                SettingDef::bool("rust.inlay.closure_captures", "Closure capture hints", PAGE, false)
                    .help("What each closure captures, and how (by value, by reference).")
                    .section("Inlay Hints"),
                SettingDef::choice(
                    "rust.inlay.discriminants",
                    "Enum discriminant hints",
                    PAGE,
                    &[("never", "Never"), ("fieldless", "Fieldless enums"), ("always", "Always")],
                    "never",
                )
                .section("Inlay Hints"),
                SettingDef::bool("rust.inlay.drops", "Implicit drop hints", PAGE, false)
                    .help("Where values are dropped without a `drop` call.")
                    .section("Inlay Hints"),
                // Completion (D-599), RustRover's Auto Import and postfix
                // settings.
                SettingDef::bool(
                    "rust.completion.autoimport",
                    "Complete names from other modules, adding their imports",
                    PAGE,
                    true,
                )
                .section("Completion"),
                SettingDef::text(
                    "rust.completion.autoimport.exclude",
                    "Never import",
                    PAGE,
                    "core::borrow::Borrow, core::borrow::BorrowMut",
                )
                .help("Paths completion never offers to import, separated by commas.")
                .section("Completion"),
                SettingDef::bool(
                    "rust.completion.postfix",
                    "Postfix completion (.if, .match, .let, .ok …)",
                    PAGE,
                    true,
                )
                .section("Completion"),
                SettingDef::text(
                    "rust.rustfmt.extra_args",
                    "Additional arguments",
                    PAGE,
                    "",
                )
                .help("Given to rustfmt when it formats (⌥⌘L, Reformat File, saving) and to Reformat Cargo Project, e.g. `--unstable-features`. Its options (max_width…) are on Editor ▸ Code Style ▸ Rust.")
                .section("Rustfmt"),
                // RustRover's Settings ▸ Build, Execution, Deployment ▸
                // Debugger ▸ Rust (D-635): the debugger, and Break on
                // panic (intellij-rust's `RsDebuggerSettings`).
                // RustRover's choice of debugger (S22): LLDB or GDB, each
                // the user's own (bundling one waits for S20).
                SettingDef::choice(
                    "rust.debugger.kind",
                    "Debugger",
                    DEBUGGER_PAGE,
                    &[
                        ("lldb", "LLDB (lldb-dap)"),
                        ("gdb", "GDB (its DAP mode, GDB 14 or later)"),
                    ],
                    "lldb",
                )
                .help("Which debugger debugs Rust programs. GDB doesn't run on macOS on Apple silicon."),
                SettingDef::text(
                    "rust.debugger.path",
                    "LLDB (lldb-dap)",
                    DEBUGGER_PAGE,
                    "lldb-dap",
                )
                .help("A name or a full path; on macOS, Xcode's is found first."),
                SettingDef::text("rust.debugger.gdb_path", "GDB", DEBUGGER_PAGE, "gdb")
                    .help("A name or a full path to GDB 14 or later (run as `gdb -i dap`)."),
                // RustRover's Data Views ▸ Rust type renderers (S22).
                SettingDef::choice(
                    "rust.debugger.renderers",
                    "Type renderers",
                    DEBUGGER_PAGE,
                    &[
                        ("rustc", "Rust compiler's"),
                        ("none", "None: values as the debugger sees them"),
                    ],
                    "rustc",
                )
                .section("Data Views")
                .help("How Rust values show in Variables, Watches and Evaluate: with the toolchain's pretty-printers (a Vec's elements, a String's text), or without (their fields as stored). Applies to sessions started after it's changed."),
                SettingDef::bool(
                    "rust.debugger.break_on_panic",
                    "Break on panic",
                    DEBUGGER_PAGE,
                    true,
                )
                .help("The debugger stops where a program panics (in std's `rust_panic`), before the panic unwinds."),
                // intellij-rust's Debugger ▸ Stepping (S14), off as there.
                SettingDef::bool(
                    "rust.debugger.skip_stdlib",
                    "Do not step into stdlib (std, core, alloc)",
                    DEBUGGER_PAGE,
                    false,
                )
                .help("Step Into goes past the standard library's functions to your code (lldb's `step-avoid-regexp`); applies to sessions started after it's changed.")
                .section("Stepping"),
            ]
            .into_iter()
            // Code Style ▸ Rust (S22): rustfmt's options.
            .chain(tooling::rust::code_style::settings())
            .collect(),
            server_config: vec![ServerConfig {
                language: "rust",
                apply: configure,
            }],
            // Its debugger (ADR 0009): LLVM's lldb-dap.
            debug_adapters: vec![DebugAdapter {
                force_step_into: Some(force_step_into),
                // LLDB's `thread jump` (S22): lldb-dap has no `goto` (a backtick: a command, not an expression).
                jump: Some(|path, line| format!("`thread jump --file \"{}\" --line {}", path.display(), line + 1)),
                // Frozen threads (S22): LLDB's `thread continue` with the
                // others' indexes, from its `thread list`.
                continue_threads: Some(oxide_workbench::language::ContinueThreads {
                    list: "`thread list",
                    command: lldb_continue,
                }),
                tune: Some(tune_debugger),
                language: "rust",
                extensions: vec!["rs"],
                adapter_id: "lldb-dap",
                args: Vec::new(),
                transport: oxide_workbench::language::DebugTransport::Stdio,
                command: |s| s.text("rust.debugger.path"),
                // RustRover's Break on panic (D-613), on by default:
                // lldb-dap has no filter for panics, so it's a function
                // breakpoint on std's `rust_panic` (`__rustc::rust_panic`
                // since Rust 1.89's mangling; lldb matches the base name).
                exception_filters: vec![oxide_workbench::language::ExceptionFilter {
                    id: "rust_panic",
                    label: "Rust: break on panic",
                    default: true,
                    function: Some("rust_panic"),
                    // Turned on and off on Debugger ▸ Rust (D-635).
                    setting: Some("rust.debugger.break_on_panic"),
                }],
                launch: launch_settings,
                console: Some(oxide_workbench::language::DebugConsole {
                    title: "LLDB",
                    prompt: "(lldb) ",
                }),
                attach: Some(oxide_workbench::language::DebugAttach {
                    // Any native process (lldb attaches to it by its id).
                    label: "Native (LLDB)",
                    accepts: |_| true,
                    args: |p| json!({ "request": "attach", "pid": p.pid }),
                    // lldb waits for it by name or path (S22).
                    wait_for: Some(|name| json!({ "request": "attach", "program": name, "waitFor": true })),
                }),
            }],
            // Its run configuration templates (D-174): Cargo, which the
            // ▶ on mains and tests makes.
            config_types: vec![
                run::config_type(Some(
                    oxide_render::Icon::from_svg(include_bytes!("../icons/cargo.svg"))
                        .expect("our own SVG"),
                )),
                // Anchor and a Surfpool localnet (S26).
                tooling::anchor::run::anchor_type(oxide_render::Icon::from_svg(include_bytes!(
                    "../icons/solana.svg"
                ))),
                // RustRover's wasm-pack (S19).
                run::wasm_pack_type(Some(
                    oxide_render::Icon::from_svg(include_bytes!("../icons/targetLib.svg"))
                        .expect("our own SVG"),
                )),
                // CLion's and RustRover's Remote Debug (S22).
                run::remote_debug_type(None),
            ],
        }
    }
}

/// cargo-llvm-cov's release archives (S14), the program at their top.
fn llvm_cov_assets() -> Vec<oxide_workbench::components::Asset> {
    use oxide_workbench::components::Asset;
    let a = |os, arch, name| Asset {
        os,
        arch,
        name,
        bin: if os == "windows" {
            "cargo-llvm-cov.exe"
        } else {
            "cargo-llvm-cov"
        },
    };
    vec![
        a(
            "macos",
            "aarch64",
            "cargo-llvm-cov-aarch64-apple-darwin.tar.gz",
        ),
        a(
            "macos",
            "x86_64",
            "cargo-llvm-cov-x86_64-apple-darwin.tar.gz",
        ),
        a(
            "linux",
            "x86_64",
            "cargo-llvm-cov-x86_64-unknown-linux-gnu.tar.gz",
        ),
        a(
            "linux",
            "aarch64",
            "cargo-llvm-cov-aarch64-unknown-linux-gnu.tar.gz",
        ),
        a(
            "windows",
            "x86_64",
            "cargo-llvm-cov-x86_64-pc-windows-msvc.zip",
        ),
        a(
            "windows",
            "aarch64",
            "cargo-llvm-cov-aarch64-pc-windows-msvc.zip",
        ),
    ]
}

/// Where rustup's llvm-tools-preview is for the default toolchain
/// (S14): its `llvm-profdata`, under the toolchain's
/// `lib/rustlib/<target>/bin`. From the disk alone (no `rustup` run):
/// `RUSTUP_HOME` (else `~/.rustup`), its `settings.toml`'s default
/// toolchain, else any toolchain that has it.
pub fn llvm_tools() -> Option<std::path::PathBuf> {
    let home = std::env::var_os("RUSTUP_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".rustup"))
        })?;
    llvm_tools_in(&home)
}

/// [`llvm_tools`] in rustup's folder `home`.
fn llvm_tools_in(home: &std::path::Path) -> Option<std::path::PathBuf> {
    let toolchains = home.join("toolchains");
    let default = std::fs::read_to_string(home.join("settings.toml"))
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.trim().strip_prefix("default_toolchain"))
                .and_then(|r| r.split('"').nth(1))
                .map(str::to_string)
        });
    let profdata = |toolchain: &std::path::Path| {
        std::fs::read_dir(toolchain.join("lib/rustlib"))
            .ok()?
            .flatten()
            .map(|t| {
                t.path().join("bin").join(if cfg!(windows) {
                    "llvm-profdata.exe"
                } else {
                    "llvm-profdata"
                })
            })
            .find(|p| p.is_file())
    };
    // `stable` names `stable-<host>`.
    let named = default.and_then(|d| {
        std::fs::read_dir(&toolchains)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n == d || n.starts_with(&format!("{d}-")))
            })
    });
    match named {
        Some(t) => profdata(&t),
        None => std::fs::read_dir(&toolchains)
            .ok()?
            .flatten()
            .find_map(|e| profdata(&e.path())),
    }
}

/// The language's part of lldb-dap's `launch`: Rust's source language,
/// and, with Do not step into stdlib (S14), intellij-rust's stepping
/// filter (`^(std|core|alloc)::`) before the program runs.
fn launch_settings(s: &Settings) -> serde_json::Value {
    let mut v = json!({ "sourceLanguages": ["rust"] });
    if s.bool("rust.debugger.skip_stdlib") {
        v["preRunCommands"] =
            json!(["settings set target.process.thread.step-avoid-regexp ^(std|core|alloc)::.*"]);
    }
    v
}

/// The debugger as Debugger ▸ Rust chooses it (S22): GDB in its DAP
/// mode, with the toolchain's pretty-printers as rust-gdb loads them and
/// stdlib skipped as asked; and, for either, the type renderers on or
/// off.
fn tune_debugger(s: &Settings, spec: &mut oxide_workbench::debug::AdapterSpec) {
    let renderers = s.text("rust.debugger.renderers") != "none";
    run::set_debug_renderers(renderers);
    if s.text("rust.debugger.kind") != "gdb" {
        return;
    }
    spec.command = s.text("rust.debugger.gdb_path");
    spec.args = run::gdb_args(renderers, s.bool("rust.debugger.skip_stdlib"));
    spec.adapter_id = "gdb";
    // lldb-dap's launch settings mean nothing to GDB.
    spec.launch = json!({});
    spec.console = Some(oxide_workbench::language::DebugConsole {
        title: "GDB",
        prompt: "(gdb) ",
    });
    // GDB's `jump` goes on from the line: a temporary breakpoint there
    // stops it again at once.
    spec.jump = Some(|path, line| {
        let at = format!("\"{}\":{}", path.display(), line + 1);
        format!("tbreak {at}\njump {at}")
    });
    spec.force_step_into = None;
    // GDB resumes a thread alone by DAP's `singleThread`, where it says so.
    spec.continue_threads = None;
}

/// Force Step Into (S19) with lldb-dap: lldb's stepping filters lifted
/// for the step (functions without debug information, and Do not step
/// into stdlib's), then put back. The leading backtick makes lldb-dap's
/// console run them as lldb commands.
fn force_step_into(s: &Settings) -> oxide_workbench::language::ForceStepInto {
    const AVOID: &str = "`settings set target.process.thread.step-avoid-regexp";
    const NODEBUG: &str = "`settings set target.process.thread.step-in-avoid-nodebug";
    let skip = s.bool("rust.debugger.skip_stdlib");
    oxide_workbench::language::ForceStepInto {
        before: vec![format!("{AVOID} \"\""), format!("{NODEBUG} false")],
        after: vec![
            if skip {
                format!("{AVOID} ^(std|core|alloc)::.*")
            } else {
                format!("{AVOID} \"\"")
            },
            format!("{NODEBUG} true"),
        ],
    }
}

/// The Rust page in Settings (Languages & Frameworks).
pub(crate) const PAGE: &str = "Languages & Frameworks/Rust";
/// RustRover's Debugger ▸ Rust page (D-635).
const DEBUGGER_PAGE: &str = "Build, Execution, Deployment/Debugger/Rust";

/// The Rust page's settings on its server: which one (D-1071), and
/// rust-analyzer's own (D-160).
fn configure(s: &Settings, server: &mut LanguageServer) {
    if !server::analyzer_chosen(s) {
        // Rust Glancer: one given or installed, else OxIDE's download.
        let home = std::env::var_os("HOME").map(PathBuf::from);
        if let Some(program) = server::glancer_program(s, home.as_deref()) {
            server.command = program;
            server.launch_for = None;
            server.download = None;
        }
        return;
    }
    *server = server::analyzer(semantic_capture);
    let path = s.text("rust.server.path");
    if !path.trim().is_empty() {
        server.command = path;
    }
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({ "inlayHints": {
            "typeHints": { "enable": s.bool("rust.inlay.types") },
            "parameterHints": { "enable": s.bool("rust.inlay.parameters") },
            "chainingHints": { "enable": s.bool("rust.inlay.chaining") },
            // S19.
            "closureReturnTypeHints": { "enable": s.text("rust.inlay.closure_returns") },
            "lifetimeElisionHints": { "enable": s.text("rust.inlay.lifetimes") },
            "expressionAdjustmentHints": { "enable": s.text("rust.inlay.adjustments") },
            "bindingModeHints": { "enable": s.bool("rust.inlay.binding_modes") },
            "closureCaptureHints": { "enable": s.bool("rust.inlay.closure_captures") },
            "discriminantHints": { "enable": s.text("rust.inlay.discriminants") },
            "implicitDrops": { "enable": s.bool("rust.inlay.drops") },
        } }),
    );
    // Completion (D-599).
    let exclude: Vec<serde_json::Value> = list(&s.text("rust.completion.autoimport.exclude"))
        .into_iter()
        .map(|p| json!({ "path": p, "type": "always" }))
        .collect();
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({
            "completion": {
                "autoimport": { "enable": s.bool("rust.completion.autoimport"), "exclude": exclude },
                "postfix": { "enable": s.bool("rust.completion.postfix") },
            },
        }),
    );
    // rustfmt's extra arguments (D-593), and the code style's (S22).
    let extra = tooling::rust::code_style::rustfmt_extra(s);
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({ "rustfmt": { "extraArgs": extra } }),
    );
}

/// A setting's list: its items separated by commas, semicolons or spaces.
pub fn list(text: &str) -> Vec<String> {
    text.split([',', ';', ' '])
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect()
}

/// The workspace rust-analyzer loads for `file`: the outermost directory
/// above it with a `Cargo.toml`, stopping at one that declares
/// `[workspace]` (a workspace's members have their own manifests).
pub fn workspace_root(file: &Path) -> Option<PathBuf> {
    let mut found = None;
    let mut dir = file.parent();
    while let Some(d) = dir {
        let manifest = d.join("Cargo.toml");
        if manifest.is_file() {
            found = Some(d.to_path_buf());
            // A `[workspace]` table ends the search: that's the root.
            if std::fs::read_to_string(&manifest).is_ok_and(|t| t.contains("[workspace]")) {
                break;
            }
        }
        dir = d.parent();
    }
    found
}

/// The highlights query: tree-sitter-rust's, curated for OxIDE (see the
/// header of `queries/highlights.scm`; MIT, licence alongside).
pub const RUST_HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
pub const RUST_INJECTIONS: &str = include_str!("../queries/injections.scm");
/// The shapes OxIDE's own intentions work on (D-512).
const INTENTIONS: &str = include_str!("../queries/intentions.scm");

/// rust-analyzer's semantic token types (beyond LSP's standard ones) as
/// highlight captures. Punctuation and operator subtypes keep the
/// grammar's colours.
fn semantic_capture(ty: &str, modifiers: &[&str]) -> Option<&'static str> {
    Some(match ty {
        "builtinType" => "type.builtin",
        "typeAlias" | "union" => "type",
        "lifetime" => "lifetime",
        "label" => "label",
        "selfKeyword" => "variable.builtin",
        "selfTypeKeyword" => "keyword",
        // `if`, `match`, `return`…: a theme may set them apart (D-1078).
        "keyword" if modifiers.contains(&"controlFlow") => "keyword.control",
        "const" => "constant",
        "static" => "constant.static",
        "boolean" => "boolean",
        "character" => "character",
        "escapeSequence" | "formatSpecifier" => "escape",
        "invalidEscapeSequence" => "error",
        // Names to import (D-601), styled as errors.
        "unresolvedReference" => "error.unresolved",
        "attribute" | "builtinAttribute" | "derive" | "deriveHelper" | "toolModule" => "attribute",
        "procMacro" | "macroBang" => "function.macro",
        "variable" | "parameter" if modifiers.contains(&"mutable") => "variable.mutable",
        _ => return standard_semantic_capture(ty, modifiers),
    })
}

/// intellij-rust's icon for a symbol (MIT; see icons/README.md): a
/// function in an `impl` or `trait` is a method.
fn symbol_icon(kind: &str, parent_kind: Option<&str>) -> Option<oxide_render::Icon> {
    use std::sync::OnceLock;
    macro_rules! icon {
        ($file:literal) => {{
            static ICON: OnceLock<oxide_render::Icon> = OnceLock::new();
            ICON.get_or_init(|| {
                oxide_render::Icon::from_svg(include_bytes!(concat!("../icons/", $file)))
                    .expect("bundled icon is valid SVG")
            })
            .clone()
        }};
    }
    let in_type = matches!(parent_kind, Some("impl_item" | "trait_item"));
    Some(match kind {
        "function_item" | "function_signature_item" if in_type => icon!("method.svg"),
        "function_item" | "function_signature_item" => icon!("function.svg"),
        "mod_item" => icon!("module.svg"),
        "impl_item" => icon!("impl.svg"),
        "trait_item" => icon!("trait.svg"),
        "struct_item" => icon!("struct.svg"),
        "enum_item" => icon!("enum.svg"),
        "enum_variant" => icon!("enumVariant.svg"),
        "union_item" => icon!("union.svg"),
        "macro_definition" => icon!("macro.svg"),
        "type_item" => icon!("typeAlias.svg"),
        "const_item" => icon!("constant.svg"),
        "static_item" => icon!("static.svg"),
        "field_declaration" => icon!("field.svg"),
        _ => return None,
    })
}

/// Blocks that get sticky headers (D-141): items, then control flow and
/// closures, as RustRover's sticky lines.
const RUST_SCOPES: &[&str] = &[
    "mod_item",
    "impl_item",
    "trait_item",
    "function_item",
    "struct_item",
    "enum_item",
    "union_item",
    "macro_definition",
    "if_expression",
    "match_expression",
    "for_expression",
    "while_expression",
    "loop_expression",
    "closure_expression",
];

/// Symbols in breadcrumbs (D-143), with a suffix for each label.
const RUST_SYMBOLS: &[(&str, &str)] = &[
    ("mod_item", ""),
    ("impl_item", ""),
    ("trait_item", ""),
    ("function_item", "()"),
    ("function_signature_item", "()"),
    ("struct_item", ""),
    ("enum_item", ""),
    ("union_item", ""),
    ("macro_definition", "!"),
    ("type_item", ""),
    ("const_item", ""),
    ("static_item", ""),
    ("enum_variant", ""),
    ("field_declaration", ""),
];

/// Who can see a Rust item (D-233): `pub` from anywhere, `pub(crate)`,
/// `pub(super)` and `pub(in …)` from somewhere narrower, nothing only its
/// module. No mark where visibility isn't the item's own: `impl` blocks,
/// enum variants and their fields, `macro_rules!` (`#[macro_export]`
/// decides), and members of a trait or of a trait's `impl` (as visible
/// as the trait).
fn rust_visibility(
    kind: &str,
    parent_kind: Option<&str>,
    parent_label: Option<&str>,
    modifier: Option<&str>,
) -> Option<oxide_syntax::Visibility> {
    use oxide_syntax::Visibility;
    if matches!(kind, "impl_item" | "enum_variant" | "macro_definition")
        || matches!(parent_kind, Some("trait_item" | "enum_variant"))
        || (parent_kind == Some("impl_item") && parent_label.is_some_and(|l| l.contains(" for ")))
    {
        return None;
    }
    Some(match modifier.map(str::trim) {
        Some("pub") => Visibility::Public,
        Some(m) if m.starts_with("pub") => Visibility::Restricted,
        _ => Visibility::Private,
    })
}

unsafe extern "C" {
    fn oxide_tree_sitter_rust() -> *const ();
}

/// The Rust grammar: tree-sitter-rust 0.24.2 with OxIDE's changes for
/// newer syntax, vendored (`grammar/`, D-483).
pub const LANGUAGE: tree_sitter_language::LanguageFn =
    // SAFETY: the generated parser's entry point (renamed by `build.rs`),
    // returning its static `TSLanguage`, as every grammar crate wraps it.
    unsafe { tree_sitter_language::LanguageFn::from_raw(oxide_tree_sitter_rust) };

fn rust_grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("Rust", LANGUAGE.into(), RUST_HIGHLIGHTS)?
            .with_injections(RUST_INJECTIONS)?
            .with_scopes(RUST_SCOPES)
            .with_folds(&["block_comment"], &["use_declaration", "line_comment"])
            .with_doc_comments(&["///", "//!"])
            .with_doc_block_comments(&[("/**", "*/"), ("/*!", "*/")])
            .with_symbols(RUST_SYMBOLS)
            .with_visibility("visibility_modifier", rust_visibility)
            // Locals' lifetimes, estimated (S23): what declares one, and
            // what it's dropped at the end of.
            .with_variable_scopes(
                &[
                    "let_declaration",
                    "parameter",
                    "self_parameter",
                    "closure_parameters",
                    "for_expression",
                    "match_arm",
                    "let_condition",
                ],
                &[
                    "block",
                    "function_item",
                    "closure_expression",
                    "for_expression",
                    "match_arm",
                    "if_expression",
                    "while_expression",
                ],
            ),
    )
}

/// The interim line highlighter (kept for the editor spike).
pub fn rust_highlighter() -> Highlighter {
    Box::new(highlight::rust_like)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Control-flow keywords keep their modifier as a capture of their own
    /// (D-1078); other keywords stay keywords.
    #[test]
    fn control_flow_keywords_are_set_apart() {
        assert_eq!(
            semantic_capture("keyword", &["controlFlow"]),
            Some("keyword.control")
        );
        assert_eq!(semantic_capture("keyword", &[]), Some("keyword"));
    }

    /// Completion's settings reach rust-analyzer (D-599): imports
    /// excluded, postfix.
    #[test]
    fn completion_settings_reach_the_server() {
        use oxide_workbench::settings::{Scope, Settings};
        let lang = Rust.contributions();
        let mut settings = Settings::default();
        settings.declare(lang.settings.clone());
        // rust-analyzer's settings: chosen over Rust Glancer (D-1071).
        settings.set(server::SERVER, Some(json!(server::ANALYZER)), Scope::Global);
        let spec = |settings: &Settings| {
            oxide_workbench::language::configured(
                &lang.language_servers,
                &lang.server_config,
                settings,
            )
            .remove(0)
            .settings
        };
        let v = spec(&settings);
        // The other inlay hints (S19): off, as rust-analyzer has them.
        assert_eq!(v["inlayHints"]["lifetimeElisionHints"]["enable"], "never");
        assert_eq!(v["inlayHints"]["bindingModeHints"]["enable"], false);
        settings.set(
            "rust.inlay.lifetimes",
            Some(json!("skip_trivial")),
            Scope::Global,
        );
        settings.set(
            "rust.inlay.closure_captures",
            Some(json!(true)),
            Scope::Global,
        );
        let h = &spec(&settings)["inlayHints"];
        assert_eq!(h["lifetimeElisionHints"]["enable"], "skip_trivial");
        assert_eq!(h["closureCaptureHints"]["enable"], true);
        assert_eq!(v["completion"]["autoimport"]["enable"], true);
        assert_eq!(
            v["completion"]["autoimport"]["exclude"],
            json!([
                { "path": "core::borrow::Borrow", "type": "always" },
                { "path": "core::borrow::BorrowMut", "type": "always" },
            ])
        );
        assert_eq!(v["completion"]["postfix"]["enable"], true);
        settings.set("rust.completion.postfix", Some(json!(false)), Scope::Global);
        settings.set(
            "rust.completion.autoimport.exclude",
            Some(json!("a::B;c::D")),
            Scope::Global,
        );
        let v = spec(&settings);
        assert_eq!(v["completion"]["postfix"]["enable"], false);
        assert_eq!(v["completion"]["autoimport"]["exclude"][1]["path"], "c::D");
    }

    /// Run with Coverage's tools (S14): cargo-llvm-cov from its releases
    /// for this machine, after rustup's llvm-tools-preview, found in the
    /// default toolchain (`stable` naming `stable-<host>`), else any.
    #[test]
    fn coverage_tools_are_components() {
        let c = Rust.contributions();
        let bundle = oxide_workbench::components::bundle("Rust", &c.components);
        let ids: Vec<&str> = bundle.iter().map(|c| c.id).collect();
        assert_eq!(ids, ["llvm-tools-preview", "cargo-llvm-cov"]);
        let oxide_workbench::components::Source::GitHub { assets, .. } = &bundle[1].source else {
            panic!("a GitHub release");
        };
        for (os, arch) in [
            ("macos", "aarch64"),
            ("macos", "x86_64"),
            ("linux", "x86_64"),
            ("windows", "x86_64"),
        ] {
            assert!(
                assets.iter().any(|a| a.os == os && a.arch == arch),
                "{os} {arch}"
            );
        }
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let home = std::env::temp_dir().join(format!("oxide-rustup-{stamp}"));
        let _ = std::fs::remove_dir_all(&home);
        let bin = |t: &str| {
            let b = home
                .join("toolchains")
                .join(t)
                .join("lib/rustlib/aarch64-apple-darwin/bin");
            std::fs::create_dir_all(&b).unwrap();
            b
        };
        assert_eq!(llvm_tools_in(&home), None);
        bin("stable-aarch64-apple-darwin");
        let nightly = bin("nightly-aarch64-apple-darwin").join("llvm-profdata");
        std::fs::write(&nightly, "").unwrap();
        assert_eq!(
            llvm_tools_in(&home),
            Some(nightly.clone()),
            "any, with no default"
        );
        std::fs::write(
            home.join("settings.toml"),
            "default_toolchain = \"stable\"\n",
        )
        .unwrap();
        assert_eq!(
            llvm_tools_in(&home),
            None,
            "the default's own, which lacks it"
        );
        let stable = bin("stable-aarch64-apple-darwin").join("llvm-profdata");
        std::fs::write(&stable, "").unwrap();
        assert_eq!(llvm_tools_in(&home), Some(stable));
        let _ = std::fs::remove_dir_all(&home);
    }

    /// Do not step into stdlib (S14): intellij-rust's stepping filter goes
    /// to lldb before the program runs, only when it's on.
    #[test]
    fn stepping_into_the_standard_library_is_avoided_when_asked() {
        use oxide_workbench::settings::{Scope, Settings};
        let lang = Rust.contributions();
        let mut settings = Settings::default();
        settings.declare(lang.settings.clone());
        let launch = lang.debug_adapters[0].launch;
        assert_eq!(launch(&settings), json!({ "sourceLanguages": ["rust"] }));
        settings.set(
            "rust.debugger.skip_stdlib",
            Some(json!(true)),
            Scope::Global,
        );
        assert_eq!(
            launch(&settings)["preRunCommands"],
            json!(["settings set target.process.thread.step-avoid-regexp ^(std|core|alloc)::.*"])
        );
        // Force Step Into (S19): the filters lifted for the step, the
        // stdlib's put back after (checked live: lldb-dap's console runs
        // these and `settings show` reports them).
        let force = lang.debug_adapters[0].force_step_into.unwrap()(&settings);
        assert_eq!(
            force.before,
            [
                "`settings set target.process.thread.step-avoid-regexp \"\"",
                "`settings set target.process.thread.step-in-avoid-nodebug false"
            ]
        );
        assert_eq!(
            force.after[0],
            "`settings set target.process.thread.step-avoid-regexp ^(std|core|alloc)::.*"
        );
    }

    #[test]
    fn contributes_the_grammar_server_and_runnables() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/axum-service")
            .canonicalize()
            .unwrap();
        let c = Rust.contributions();
        // Rust Glancer unless rust-analyzer is chosen (D-1071).
        assert_eq!(c.language_servers[0].command, "rust-glancer");
        assert_eq!(c.language_servers[0].args, ["lsp"]);
        assert!(c.language_servers[0].download.is_some());
        assert_eq!(
            (c.language_servers[0].root_for)(&fixture.join("src/main.rs")).unwrap(),
            fixture
        );
        assert!(c.grammars[0].extensions.contains(&"rs"));
        let g = (c.grammars[0].make)().expect("the Rust grammar and query load");
        assert!(g.capture_names().contains(&"keyword"));
        assert!(RUST_HIGHLIGHTS.contains("(field_identifier) @property"));
        assert_eq!(c.runnables[0].language, Rust.id());
    }

    #[test]
    fn workspace_root_stops_at_the_workspace() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/axum-service")
            .canonicalize()
            .unwrap();
        // The fixture declares its own `[workspace]`, so OxIDE's root (which
        // also has a Cargo.toml further up) isn't chosen.
        assert_eq!(
            workspace_root(&root.join("src/routes/todos.rs")),
            Some(root)
        );
    }
}

#[cfg(test)]
mod highlight_tests {
    use super::*;
    use oxide_syntax::SyntaxDoc;

    /// Breadcrumb symbols (D-143): named items by name (functions with
    /// `()`), an `impl` by its header.
    #[test]
    fn symbols_around_a_position_for_breadcrumbs() {
        let src = "mod api {\n    impl<T> Display for Thing<T> where T: Clone {\n        fn fmt(&self) {\n            let x = 1;\n        }\n    }\n}\n";
        let rope = oxide_syntax::Rope::from_str(src);
        let doc = SyntaxDoc::new(
            std::sync::Arc::new(rust_grammar().unwrap()),
            &oxide_syntax::Languages::none(),
            &rope,
        );
        let at = src.find("x = 1").unwrap();
        let found: Vec<(String, usize, &str)> = doc
            .symbols_at(&rope, at)
            .into_iter()
            .map(|s| (s.label, s.line, s.kind))
            .collect();
        assert_eq!(
            found,
            [
                ("api".to_string(), 0, "mod_item"),
                ("impl<T> Display for Thing<T>".to_string(), 1, "impl_item"),
                ("fmt()".to_string(), 2, "function_item")
            ]
        );
        assert!(
            doc.symbols_at(&rope, src.len()).is_empty(),
            "outside everything"
        );
    }

    /// Symbols' visibility (D-233): `pub`, `pub(crate)` and none; no mark
    /// for impls, trait members, trait impls' methods and variants.
    #[test]
    fn symbols_know_who_can_see_them() {
        use oxide_syntax::Visibility::*;
        let src = "pub struct A { pub x: u8, y: u8 }\n\
                   pub(crate) fn f() {}\n\
                   fn g() {}\n\
                   impl A { pub fn new() {} fn helper() {} }\n\
                   impl Clone for A { fn clone(&self) -> Self { todo!() } }\n\
                   trait T { fn t(); }\n\
                   enum E { V { a: u8 } }\n";
        let rope = oxide_syntax::Rope::from_str(src);
        let doc = SyntaxDoc::new(
            std::sync::Arc::new(rust_grammar().unwrap()),
            &oxide_syntax::Languages::none(),
            &rope,
        );
        let vis = |parent: Option<usize>| -> Vec<(String, Option<oxide_syntax::Visibility>)> {
            doc.symbol_children(&rope, parent)
                .into_iter()
                .map(|s| (s.label, s.visibility))
                .collect()
        };
        let top = doc.symbol_children(&rope, None);
        assert_eq!(
            vis(None),
            [
                ("A".into(), Some(Public)),
                ("f()".into(), Some(Restricted)),
                ("g()".into(), Some(Private)),
                ("impl A".into(), None),
                ("impl Clone for A".into(), None),
                ("T".into(), Some(Private)),
                ("E".into(), Some(Private)),
            ]
        );
        assert_eq!(
            vis(Some(top[0].start)),
            [("x".into(), Some(Public)), ("y".into(), Some(Private))]
        );
        assert_eq!(
            vis(Some(top[3].start)),
            [
                ("new()".into(), Some(Public)),
                ("helper()".into(), Some(Private))
            ]
        );
        assert_eq!(vis(Some(top[4].start)), [("clone()".into(), None)]);
        assert_eq!(vis(Some(top[5].start)), [("t()".into(), None)]);
        let variant = doc.symbol_children(&rope, Some(top[6].start));
        assert_eq!(variant[0].visibility, None);
        assert_eq!(vis(Some(variant[0].start)), [("a".into(), None)]);
    }

    /// Next / Previous Method's stops (D-587): functions, methods and
    /// what holds them (a struct with fields, an impl, a trait), in order;
    /// not fields or unit variants.
    #[test]
    fn method_stops_are_functions_and_containers() {
        let src = "struct A { x: u8 }\n\
                   fn f() {}\n\
                   impl A {\n    fn new() {}\n    fn helper() {}\n}\n\
                   enum E { One, Two }\n";
        let rope = oxide_syntax::Rope::from_str(src);
        let doc = SyntaxDoc::new(
            std::sync::Arc::new(rust_grammar().unwrap()),
            &oxide_syntax::Languages::none(),
            &rope,
        );
        let at = |s: &str| src.find(s).unwrap();
        assert_eq!(
            doc.method_starts(&rope),
            [
                at("struct A"),
                at("fn f"),
                at("impl A"),
                at("fn new"),
                at("fn helper"),
                at("enum E"),
            ]
        ); // Separators go over their first lines, attributes included.
        let src2 = "#[derive(Debug)]\nstruct S { a: u8 }\n\nfn g() {}\n";
        let rope2 = oxide_syntax::Rope::from_str(src2);
        let doc2 = SyntaxDoc::new(
            std::sync::Arc::new(rust_grammar().unwrap()),
            &oxide_syntax::Languages::none(),
            &rope2,
        );
        assert_eq!(doc2.method_head_lines(&rope2), [0, 3]);
    }

    /// Where hints over a symbol go (D-481): above its attributes (their
    /// own nodes in Rust), below its doc comment; its last line; its name,
    /// even where the node starts with it (a variant), and none for an
    /// `impl`.
    #[test]
    fn symbols_know_their_head_end_and_name() {
        let src = "/// Docs.\n#[derive(Debug)]\n#[allow(dead_code)]\npub enum E {\n    #[error(\"a\")]\n    A,\n    B,\n}\n\nimpl E {}\n";
        let rope = oxide_syntax::Rope::from_str(src);
        let doc = SyntaxDoc::new(
            std::sync::Arc::new(rust_grammar().unwrap()),
            &oxide_syntax::Languages::none(),
            &rope,
        );
        let top = doc.symbol_children(&rope, None);
        let e = &top[0];
        assert_eq!(
            (e.head_line, e.line, e.end_line),
            (1, 3, 7),
            "below the doc comment"
        );
        assert_eq!(e.name_start, Some(src.find("E {").unwrap()));
        let vs = doc.symbol_children(&rope, Some(e.start));
        assert_eq!(
            (vs[0].head_line, vs[0].line),
            (4, 5),
            "the variant's attribute"
        );
        assert_eq!(
            vs[0].name_start,
            Some(vs[0].start),
            "a name where the node starts"
        );
        assert_eq!((vs[1].head_line, vs[1].line), (6, 6));
        assert_eq!(top[1].name_start, None, "an impl has no name");
    }

    /// Breadcrumb popups (D-145): a file's top-level symbols, a symbol's
    /// members (not their members), each with the Rust icon for it.
    #[test]
    fn symbols_inside_a_file_and_a_symbol() {
        let src = "struct Todo {\n    id: u32,\n}\n\nimpl Todo {\n    fn new() -> Self {\n        fn helper() {}\n        todo!()\n    }\n    const MAX: u32 = 3;\n}\n\nfn main() {}\n";
        let rope = oxide_syntax::Rope::from_str(src);
        let doc = SyntaxDoc::new(
            std::sync::Arc::new(rust_grammar().unwrap()),
            &oxide_syntax::Languages::none(),
            &rope,
        );
        let labels = |syms: Vec<oxide_syntax::Symbol>| -> Vec<String> {
            syms.into_iter().map(|s| s.label).collect()
        };
        let top = doc.symbol_children(&rope, None);
        assert_eq!(labels(top.clone()), ["Todo", "impl Todo", "main()"]);
        let members = doc.symbol_children(&rope, Some(top[1].start));
        assert_eq!(members[0].parent_kind, Some("impl_item"));
        assert_eq!(labels(members.clone()), ["new()", "MAX"]);
        assert_eq!(
            labels(doc.symbol_children(&rope, Some(top[0].start))),
            ["id"]
        );
        // A function in an impl is a method; at the top, a function.
        let icon = |s: &oxide_syntax::Symbol| symbol_icon(s.kind, s.parent_kind);
        assert_eq!(
            icon(&members[0]),
            symbol_icon("function_item", Some("trait_item"))
        );
        assert_ne!(icon(&members[0]), icon(&top[2]));
        assert!(top.iter().chain(&members).all(|s| icon(s).is_some()));
    }

    /// Sticky header scopes (D-141): the blocks around a line, outermost
    /// first, by their first and last lines; one-line blocks left out.
    #[test]
    fn scopes_around_a_line_for_sticky_headers() {
        let src = "impl Foo {\n    #[inline]\n    fn bar(&self) {\n        if self.x {\n            a();\n        }\n        let f = |y| y + 1;\n    }\n}\n";
        let rope = oxide_syntax::Rope::from_str(src);
        let doc = SyntaxDoc::new(
            std::sync::Arc::new(rust_grammar().unwrap()),
            &oxide_syntax::Languages::none(),
            &rope,
        );
        assert_eq!(doc.scopes_at(&rope, 4), [(0, 8), (2, 7), (3, 5)]);
        // A blank-ish line in the fn body, and the closure on one line.
        assert_eq!(doc.scopes_at(&rope, 6), [(0, 8), (2, 7)]);
        // The attribute isn't part of the fn: the header is the `fn` line.
        assert_eq!(doc.scopes_at(&rope, 1), [(0, 8)]);
    }

    /// (text, capture) for each span on `row` of `src`.
    fn spans(src: &str, row: usize) -> Vec<(String, String)> {
        let rope = oxide_syntax::Rope::from_str(src);
        let doc = SyntaxDoc::new(
            std::sync::Arc::new(rust_grammar().unwrap()),
            &oxide_syntax::Languages::none(),
            &rope,
        );
        let line = rope.line(row).to_string();
        doc.highlight_lines(&rope, row..row + 1)[0]
            .iter()
            .map(|s| {
                (
                    line[s.bytes.clone()].to_string(),
                    doc.grammar().capture_names()[s.capture as usize].to_string(),
                )
            })
            .collect()
    }

    /// Rust's and Markdown's grammars, found by name as the workbench
    /// finds them.
    fn languages() -> oxide_syntax::Languages {
        let langs: Vec<Box<dyn Language>> = vec![
            Box::new(Rust),
            Box::new(oxide_lang_markdown::Markdown),
            Box::new(oxide_lang_sql::Sql),
        ];
        let grammars: Vec<_> = oxide_workbench::language::contributions(&langs)
            .grammars
            .into_iter()
            .map(|g| (g.names, std::sync::Arc::new((g.make)().unwrap())))
            .collect();
        oxide_syntax::Languages::new(move |name| {
            grammars
                .iter()
                .find(|(names, _)| names.contains(&name))
                .map(|(_, g)| g.clone())
        })
    }

    /// SQL in database queries (D-594): sqlx's `query!` and `query_as!`
    /// (after its type), its `query` function and Diesel's `sql_query`,
    /// raw strings too; other strings stay strings.
    #[test]
    fn query_strings_are_sql() {
        let src = r##"fn f() {
    sqlx::query!("SELECT id FROM todos WHERE done = $1", true);
    let t = query_as!(Todo, r#"SELECT * FROM todos"#);
    sqlx::query("DELETE FROM todos").execute(&pool);
    diesel::sql_query("UPDATE todos SET done = true");
    println!("SELECT not sql");
}
"##;
        let rope = oxide_syntax::Rope::from_str(src);
        let langs = languages();
        let doc = SyntaxDoc::new(langs.get("rust").unwrap(), &langs, &rope);
        let sql: Vec<String> = doc
            .injections()
            .iter()
            .filter(|i| i.grammar.name.eq_ignore_ascii_case("sql"))
            .flat_map(|i| {
                i.ranges
                    .iter()
                    .map(|r| src[r.start_byte..r.end_byte].to_string())
            })
            .collect();
        assert_eq!(
            sql,
            [
                "SELECT id FROM todos WHERE done = $1",
                "SELECT * FROM todos",
                "DELETE FROM todos",
                "UPDATE todos SET done = true",
            ],
            "{sql:?}"
        );
        // The keywords are coloured as SQL's.
        let layers = doc.highlight_layers(&rope, 1..2);
        let line = rope.line(1).to_string();
        let sql_keyword = layers.iter().any(|l| {
            l.grammar.name.eq_ignore_ascii_case("sql")
                && l.rows[0].iter().any(|s| &line[s.bytes.clone()] == "SELECT")
        });
        assert!(sql_keyword, "SELECT highlighted by SQL's grammar");
        // A server's "string" token isn't drawn over it (D-594): SQL's
        // spans are another language's.
        let foreign = oxide_workbench::syntax::foreign_spans(&layers, 1);
        assert!(
            foreign[0].iter().any(|r| &line[r.clone()] == "SELECT"),
            "{foreign:?}"
        );
        let plain = doc.highlight_layers(&rope, 5..6);
        assert!(oxide_workbench::syntax::foreign_spans(&plain, 1)[0].is_empty());
    }

    #[test]
    fn doc_comments_are_markdown() {
        let src = "/// Returns **all** items, see [`Todo`].
///
/// ```
/// let n = list().len();
/// ```
fn list() -> Vec<Todo> { vec![] }
";
        let rope = oxide_syntax::Rope::from_str(src);
        let langs = languages();
        let rust = langs.get("rust").unwrap();
        let doc = SyntaxDoc::new(rust, &langs, &rope);
        let names: Vec<_> = doc.injections().iter().map(|i| i.grammar.name).collect();
        assert!(
            names.contains(&"markdown") && names.contains(&"markdown_inline"),
            "{names:?}"
        );
        let layers = doc.highlight_layers(&rope, 0..1);
        let line = rope.line(0).to_string();
        let captured: Vec<(String, String)> = layers
            .iter()
            .flat_map(|l| {
                let n = l.grammar.capture_names();
                l.rows[0]
                    .iter()
                    .map(|s| {
                        (
                            line[s.bytes.clone()].to_string(),
                            n[s.capture as usize].to_string(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        assert!(
            captured.contains(&("all".into(), "text.strong".into())),
            "{captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|(t, c)| t.contains("Todo") && c == "text.literal"),
            "{captured:?}"
        );
    }

    #[test]
    fn the_curated_query_colours_like_intellij() {
        let src =
            "/// Docs\nfn f(s: &S) {\n    s.items.read().unwrap();\n    let x = MAX_LEN;\n}\n";
        let l2 = spans(src, 2);
        assert!(
            l2.contains(&("items".into(), "property".into())),
            "a field: {l2:?}"
        );
        assert!(
            l2.contains(&("read".into(), "function.method".into())),
            "a method call: {l2:?}"
        );
        assert!(
            l2.contains(&("unwrap".into(), "function.method".into())),
            "{l2:?}"
        );
        let l0 = spans(src, 0);
        assert!(
            l0.iter().any(|(_, c)| c == "comment.documentation"),
            "doc comment: {l0:?}"
        );
        let l3 = spans(src, 3);
        assert!(
            l3.contains(&("MAX_LEN".into(), "constant".into())),
            "{l3:?}"
        );
    }
}

#[cfg(test)]
mod grammar_tests {
    use oxide_syntax::tree_sitter::Parser;

    fn errors(src: &str) -> bool {
        let mut p = Parser::new();
        p.set_language(&crate::LANGUAGE.into()).unwrap();
        p.parse(src, None).unwrap().root_node().has_error()
    }

    #[test]
    fn newer_syntax_parses() {
        for src in [
            "pub const trait Iterator { fn size_hint(&self) -> usize { 0 } }",
            "pub(crate) const unsafe trait BytewiseEq<Rhs = Self>: [const] PartialEq<Rhs> {}",
            "const impl<T> RangeBounds<T> for RangeFull { fn f() {} }",
            "fn f<T: [const] Destruct + ~const Clone>(x: impl [const] FnMut() -> u8 + [const] Destruct) \
             where F: const FnOnce<()>, R: [const] Try<Residual: [const] Residual<u8>> {}",
            "fn f() { let g = const |x: u8| x + 1; super let y = 1; }",
            "unsafe extern \"C\" { pub safe fn abs(x: i32) -> i32; safe static N: u8; unsafe static M: u8; }",
            "trait T { final fn share(&self) -> Self { todo!() } }",
            "pub macro addr_of_mut($place:expr) { &raw mut $place }",
            "macro rules { ($x:expr) => { $x } }",
        ] {
            assert!(!errors(src), "{src}");
        }
    }

    #[test]
    fn contextual_words_stay_names() {
        for src in [
            "fn f(safe: bool, auto: u8) { let safe = 1; safe + 1; auto.connect(); }",
            "fn g(row: bool) -> u8 { if row { auto } else { zero } }",
            "struct S { safe: bool, auto: bool }",
        ] {
            assert!(!errors(src), "{src}");
        }
    }
}

/// Surround With's templates (⌥⌘T, D-512).
const SURROUND: &[oxide_workbench::language::SurroundTemplate] = {
    use oxide_workbench::language::SurroundTemplate as T;
    &[
        T {
            title: "if",
            head: "if $0 {",
            tail: "}",
        },
        T {
            title: "if / else",
            head: "if $0 {",
            tail: "} else {\n}",
        },
        T {
            title: "while",
            head: "while $0 {",
            tail: "}",
        },
        T {
            title: "for",
            head: "for $0 in  {",
            tail: "}",
        },
        T {
            title: "loop",
            head: "loop {$0",
            tail: "}",
        },
        T {
            title: "{ }",
            head: "{$0",
            tail: "}",
        },
        T {
            title: "unsafe { }",
            head: "unsafe {$0",
            tail: "}",
        },
    ]
};

/// The language's own intentions (D-512).
fn intentions() -> Vec<oxide_workbench::language::IntentionContribution> {
    let lang: oxide_syntax::tree_sitter::Language = crate::LANGUAGE.into();
    vec![oxide_workbench::language::IntentionContribution {
        extensions: vec!["rs"],
        find: std::sync::Arc::new(|_: &str, _: std::ops::Range<usize>| Vec::new()),
        hide_kinds: Vec::new(),
        surround: SURROUND.to_vec(),
        unwrap: Some(
            oxide_workbench::intentions_query::unwrapper(lang, INTENTIONS)
                .expect("bundled intentions query compiles"),
        ),
        find_at: None,
        hide_titles: Vec::new(),
    }]
}

#[cfg(test)]
mod intention_tests {
    use oxide_workbench::intentions_query::apply;

    fn found(src: &str, unwrap: bool) -> Vec<(&'static str, String, String)> {
        let i = src.find('|').unwrap();
        let text = src.replacen('|', "", 1);
        let all = super::intentions();
        let f = &all[0];
        let list = if unwrap {
            (f.unwrap.as_ref().unwrap())(&text, i..i)
        } else {
            (f.find)(&text, i..i)
        };
        list.into_iter()
            .map(|x| (x.id, x.title, apply(&text, &x.edits)))
            .collect()
    }

    fn ids(src: &str) -> Vec<&'static str> {
        found(src, false).into_iter().map(|x| x.0).collect()
    }

    #[test]
    fn rust_surround_and_unwrap() {
        assert!(
            ids("fn f() { i|f a { x() } else { y() } }").is_empty(),
            "rust-analyzer's"
        );
        let u = found(
            "fn f() {\n    if a {\n        x();\n    } else {\n        y|();\n        z\n    }\n}\n",
            true,
        );
        assert_eq!(u[0].1, "Unwrap 'else...'");
        assert_eq!(u[0].2, "fn f() {\n    y();\n    z\n}\n");
        let c = &super::intentions()[0];
        let text = "fn f() {\n    go();\n}\n";
        let s = oxide_workbench::intentions_query::surround(text, 13..13, &c.surround);
        let l = s.iter().find(|i| i.title == "loop").unwrap();
        assert_eq!(
            apply(text, &l.edits),
            "fn f() {\n    loop {\n        go();\n    }\n}\n"
        );
    }

    /// Debugger ▸ Rust (S22): GDB in its DAP mode, its pretty-printers
    /// and stdlib skipping as arguments, its console and jump; LLDB as it
    /// was; the type renderers off for either.
    #[test]
    fn the_debugger_is_lldb_or_gdb() {
        use oxide_workbench::settings::{Scope, Settings};
        use serde_json::json;
        let mut s = Settings::default();
        s.declare(oxide_workbench::language::Language::contributions(&crate::Rust).settings);
        let spec = || oxide_workbench::debug::AdapterSpec {
            command: "lldb-dap".into(),
            args: Vec::new(),
            transport: oxide_workbench::language::DebugTransport::Stdio,
            adapter_id: "lldb-dap",
            launch: json!({ "sourceLanguages": ["rust"] }),
            offers_exceptions: true,
            console: None,
            force_step_into: None,
            jump: None,
            continue_threads: None,
        };
        let mut lldb = spec();
        crate::tune_debugger(&s, &mut lldb);
        assert_eq!(lldb.command, "lldb-dap", "as it was");
        assert!(crate::run::debug_renderers_for_tests());
        s.set("rust.debugger.kind", Some(json!("gdb")), Scope::Global);
        s.set(
            "rust.debugger.skip_stdlib",
            Some(json!(true)),
            Scope::Global,
        );
        s.set(
            "rust.debugger.renderers",
            Some(json!("none")),
            Scope::Global,
        );
        let mut gdb = spec();
        crate::tune_debugger(&s, &mut gdb);
        assert_eq!(gdb.command, "gdb");
        assert_eq!(gdb.args, ["-i", "dap", "-iex", "skip -gfi /rustc/*"]);
        assert_eq!(gdb.launch, json!({}));
        assert_eq!(gdb.console.map(|c| c.title), Some("GDB"));
        let jump = gdb.jump.unwrap()(std::path::Path::new("/p/src/main.rs"), 4);
        assert_eq!(
            jump,
            "tbreak \"/p/src/main.rs\":5\njump \"/p/src/main.rs\":5"
        );
        assert!(!crate::run::debug_renderers_for_tests());
        crate::run::set_debug_renderers(true);
        // With the renderers: rust-gdb's directory and safe path.
        s.set(
            "rust.debugger.renderers",
            Some(json!("rustc")),
            Scope::Global,
        );
        let mut gdb = spec();
        crate::tune_debugger(&s, &mut gdb);
        if gdb.args.len() > 4 {
            assert!(
                gdb.args[2].starts_with("--directory=") && gdb.args[2].ends_with("lib/rustlib/etc")
            );
            assert!(gdb.args[4].starts_with("add-auto-load-safe-path "));
        }
    }
}

/// LLDB's `thread continue` for the threads of these ids (S22), from its
/// `thread list` (`thread #2: tid = 0x7b942ad, …`): their indexes.
fn lldb_continue(listing: &str, tids: &[i64]) -> Option<String> {
    let idxs: Vec<String> = listing
        .lines()
        .filter_map(|l| {
            let l = l.trim_start_matches(['*', ' ']);
            let rest = l.strip_prefix("thread #")?;
            let (index, rest) = rest.split_once(':')?;
            let hex = rest.trim().strip_prefix("tid = 0x")?;
            let hex: String = hex.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            let tid = i64::from_str_radix(&hex, 16).ok()?;
            tids.contains(&tid).then(|| index.trim().to_string())
        })
        .collect();
    (!idxs.is_empty()).then(|| format!("`thread continue {}", idxs.join(" ")))
}

#[cfg(test)]
mod lldb_tests {
    /// Frozen threads (S22): the indexes of the threads to continue.
    #[test]
    fn lldb_continues_threads_by_index() {
        let listing = "Process 87142 stopped\n* thread #1: tid = 0x7b94104, 0x0000000100003048 app`main at main.rs:6:5, name = 'main'\n  thread #2: tid = 0x7b942ad, 0x0000000194104a10 libsystem_kernel.dylib`__mmap + 8, name = 'worker'\n";
        assert_eq!(
            super::lldb_continue(listing, &[0x7b942ad]).as_deref(),
            Some("`thread continue 2")
        );
        assert_eq!(
            super::lldb_continue(listing, &[0x7b94104, 0x7b942ad]).as_deref(),
            Some("`thread continue 1 2")
        );
        assert_eq!(super::lldb_continue(listing, &[5]), None);
    }
}

#[cfg(test)]
mod lifetime_tests {
    /// Where locals are dropped (S23): a `let` at its block's end, a
    /// parameter at its function's, a `for` pattern at the loop's; uses
    /// and items declare nothing.
    #[test]
    fn variable_scopes() {
        let grammar = super::rust_grammar().unwrap();
        let src = "fn f(a: u32) -> u32 {\n    let b = a + 1;\n    {\n        let c = b;\n    }\n    for i in 0..b { let _ = i; }\n    b\n}\n";
        let mut parser = oxide_syntax::tree_sitter::Parser::new();
        parser.set_language(&super::LANGUAGE.into()).unwrap();
        let tree = parser.parse(src, None).unwrap();
        let at = |needle: &str, nth: usize| {
            let i = src.match_indices(needle).nth(nth).unwrap().0;
            // The one-letter name the needle starts with.
            oxide_syntax::variable_scope_end(&grammar, &tree, i..i + 1)
        };
        let end_of = |s: &str| src.find(s).unwrap() + s.len();
        // `a`: the parameter, to the function's end.
        assert_eq!(at("a", 0), Some(src.trim_end().len()), "the parameter");
        // `b`: its block (the function's body).
        assert_eq!(at("b =", 0), Some(src.trim_end().len()));
        // `c`: the inner block.
        assert_eq!(at("c =", 0), Some(end_of("let c = b;\n    }")));
        // `i`: the loop.
        assert_eq!(at("i in", 0), Some(end_of("let _ = i; }")));
        // A use, and an item's name: none.
        assert_eq!(at("a + 1", 0), None);
        assert_eq!(at("f(", 0), None);
    }
}

/// Rust's intentions as Settings ▸ Editor ▸ Intentions lists them (S23):
/// rust-analyzer's assists (its ⌥Enter intentions, D-504), each with its
/// description and example, from `assists/assists.json` (generated from
/// rust-analyzer's sources by `assists/generate.py`; rust-analyzer's
/// text, MIT OR Apache-2.0, `assists/LICENSE-rust-analyzer`). Titles come
/// from the ids (`add_explicit_type`: "Add explicit type").
fn assist_catalogue() -> Vec<oxide_workbench::language::IntentionInfo> {
    let all: Vec<serde_json::Value> =
        serde_json::from_str(include_str!("../assists/assists.json")).unwrap_or_default();
    all.iter()
        .filter_map(|a| {
            let id = a["id"].as_str()?;
            let words = id.replace('_', " ");
            let mut title = words.clone();
            if let Some(f) = words.chars().next() {
                title = f.to_uppercase().collect::<String>() + &words[f.len_utf8()..];
            }
            let text = |k: &str| a[k].as_str().unwrap_or_default().to_string();
            Some(oxide_workbench::language::IntentionInfo {
                id: id.to_string(),
                title,
                description: text("description"),
                before: text("before"),
                after: text("after"),
                ..Default::default()
            })
        })
        .collect()
}
