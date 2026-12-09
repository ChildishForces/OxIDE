//! The JavaScript and TypeScript profile (D-372): active in a folder with
//! a `package.json`, `deno.json`, `tsconfig.json` or Bun's files.
//!
//! - **The engine:** Settings ▸ Languages & Frameworks ▸ JavaScript
//!   Runtime, per project: Automatic (Deno for a `deno.json`/`deno.lock`,
//!   Bun for a `bun.lock`/`bunfig.toml`, else Node), Node, Bun or Deno. The
//!   language's run configurations (a file, a package script, tests) run
//!   on it unless one picks its own.
//! - **Tests:** Jest, Vitest, `node:test` and `bun:test`, through the
//!   language's JavaScript Tests configurations and the gutter's ▶.
//! - `node_modules` is left out of the project view and search.

pub mod compile;
pub mod install;
pub mod libraries;
pub mod prettier;
pub mod service;

use std::path::{Path, PathBuf};

use oxide_workbench::language::{LanguageServer, ServerConfig};
use oxide_workbench::profile::{Contributions, LanguageProfile};
use oxide_workbench::settings::{SettingDef, Settings};

/// The project's engine (`auto`, `node`, `bun`, `deno`).
pub const RUNTIME: &str = "javascript.runtime";
const PAGE: &str = "Languages & Frameworks/JavaScript Runtime";

/// What marks a JavaScript or TypeScript project's folder.
const MARKERS: &[&str] = &[
    "package.json",
    "deno.json",
    "deno.jsonc",
    "tsconfig.json",
    "jsconfig.json",
    "bun.lock",
    "bun.lockb",
    "bunfig.toml",
];

pub struct TypeScriptProfile;

/// A bundled icon for files with these names (our own SVGs: parsing can't
/// fail at run time).
fn project_icon(names: &[&'static str], svg: &[u8]) -> oxide_workbench::language::FileIcon {
    oxide_workbench::language::FileIcon {
        names: names.to_vec(),
        extensions: Vec::new(),
        icon: oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG"),
    }
}

/// The setting reaches the language's run configurations (as Swift's
/// toolchain does: its server's configuration is applied when settings
/// change).
fn configure(s: &Settings, _: &mut LanguageServer) {
    crate::run::set_project_runtime(&s.text(RUNTIME));
}

impl LanguageProfile for TypeScriptProfile {
    fn docs(&self) -> Vec<oxide_workbench::docs::DocPage> {
        vec![
            oxide_workbench::docs::page(
                "profile-typescript",
                include_str!("../../../docs/profile-typescript.md"),
            )
            .with_screenshots(crate::doc_shots::SCREENSHOTS),
        ]
    }

    fn id(&self) -> &'static str {
        "typescript"
    }

    fn name(&self) -> &'static str {
        "JavaScript and TypeScript"
    }

    fn detect(&self, root: &Path) -> bool {
        MARKERS.iter().any(|m| root.join(m).is_file())
    }

    fn activate(&self, root: &Path) -> Contributions {
        let notice_root = root.to_path_buf();
        Contributions {
            // File nesting (S22): the lock files under their manifest.
            nested_files: vec!["package.json: package-lock.json; npm-shrinkwrap.json; yarn.lock; pnpm-lock.yaml; bun.lockb; bun.lock"],
            // Installing packages (S19): the notices and their task.
            actions: vec![
                (install::INSTALL, "Install Dependencies".into(), None),
                (compile::COMPILE, "Compile TypeScript".into(), None),
            ],
            tasks: vec![
                Box::new(install::InstallTask::new(root.to_path_buf())),
                Box::new(compile::CompileTask::new(root.to_path_buf())),
            ],
            // Compiling (S25): Build Project with tsc, the whole
            // project's errors in Problems, New ▸ tsconfig.json.
            build: {
                let root = root.to_path_buf();
                Some(std::rc::Rc::new(move |_: &Settings| compile::build(&root)))
            },
            problem_tabs: vec![compile::problems_tab()],
            // External Libraries (S25).
            libraries: {
                let root = root.to_path_buf();
                Some(std::rc::Rc::new(move |s: &Settings| libraries::libraries(&root, s)))
            },
            new_items: vec![oxide_workbench::language::NewItem {
                title: "tsconfig.json",
                icon_for: "tsconfig.json",
                hint: "",
                kinds: Vec::new(),
                create: compile::new_tsconfig,
            }],
            editor_notices: vec![oxide_workbench::profile::EditorNotice {
                notice: std::rc::Rc::new(move |file, _| install::notice(&notice_root, file)),
                generation: std::rc::Rc::new(install::generation),
            }],
            // Build files (D-703): an agent's write of one makes the next
            // check on saving ask first. The package's manifest (its scripts) and the engine's settings.
            build_files: vec!["package.json", ".npmrc", "bunfig.toml", "deno.json", "deno.jsonc"],
            excluded_dirs: vec!["node_modules"],
            // Project files' icons, OpenIDEA's (D-1128): the manifest,
            // Bun's settings, and lock files not named `*.lock`.
            file_icons: vec![
                project_icon(&["package.json"], include_bytes!("../../../icons/npm.svg")),
                project_icon(&["bunfig.toml"], include_bytes!("../../../icons/bun.svg")),
                project_icon(
                    &["package-lock.json", "npm-shrinkwrap.json", "pnpm-lock.yaml"],
                    include_bytes!("../../../icons/lock.svg"),
                ),
            ],
            folder_kinds: vec![folder_kind],
            settings: vec![
                SettingDef::choice(
                    RUNTIME,
                    "Runtime",
                    PAGE,
                    &[
                        ("auto", "Automatic"),
                        ("node", "Node"),
                        ("bun", "Bun"),
                        ("deno", "Deno"),
                    ],
                    "auto",
                )
                .help("The JavaScript engine scripts, package scripts and tests run on. Automatic: Deno for a deno.json or deno.lock, Bun for a bun.lock or bunfig.toml, else Node. A run configuration can choose its own.")
                .per_project()
                .section("Engine"),
            ]
            .into_iter()
            .chain(service::settings())
            .chain(compile::settings(service::PAGE))
            .chain(libraries::settings())
            .collect(),
            server_config: vec![
                ServerConfig {
                    language: "typescript",
                    apply: configure,
                },
                // The language service's settings (S25).
                ServerConfig {
                    language: "typescript",
                    apply: service::configure,
                },
            ],
            ..Default::default()
        }
    }

    /// A file's project: the outermost folder above it with a marker (a
    /// workspace's root, not one of its packages).
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        file.ancestors()
            .skip(1)
            .filter(|d| MARKERS.iter().any(|m| d.join(m).is_file()))
            .last()
            .map(Path::to_path_buf)
    }
}

/// A package's folders (D-382): beside `package.json`, `src` is sources
/// and `test`, `tests` and `__tests__` test sources.
fn folder_kind(name: &str, siblings: &[&str]) -> Option<oxide_ui::tree::FolderKind> {
    use oxide_ui::tree::FolderKind;
    if !siblings.contains(&"package.json") {
        return None;
    }
    match name {
        "src" => Some(FolderKind::Sources),
        "test" | "tests" | "__tests__" => Some(FolderKind::TestSources),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_projects_and_their_root() {
        let dir = std::env::temp_dir().join("oxide-ts-profile-test");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("packages/app/src")).unwrap();
        assert!(!TypeScriptProfile.detect(&dir));
        std::fs::write(dir.join("package.json"), "{}").unwrap();
        std::fs::write(dir.join("packages/app/package.json"), "{}").unwrap();
        assert!(TypeScriptProfile.detect(&dir));
        assert_eq!(
            TypeScriptProfile.project_root(&dir.join("packages/app/src/main.ts")),
            Some(dir.clone()),
            "the workspace's root"
        );
        let deno = std::env::temp_dir().join("oxide-ts-profile-deno-test");
        let _ = std::fs::remove_dir_all(&deno);
        std::fs::create_dir_all(&deno).unwrap();
        std::fs::write(deno.join("deno.json"), "{}").unwrap();
        assert!(TypeScriptProfile.detect(&deno));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&deno);
    }
}
