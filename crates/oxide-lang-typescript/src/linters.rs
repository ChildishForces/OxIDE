//! Linters and formatters beside TypeScript's server (D-910), each its
//! language server as a companion, started only where the project uses
//! the tool (its package installed, and for ESLint its configuration):
//!
//! - **ESLint:** VS Code's ESLint server (npm `vscode-langservers-
//!   extracted`, fetched with npx as the JSON and HTML servers are), which
//!   runs the project's own `eslint`. Problems as you type, its quick
//!   fixes, Fix ESLint Problems, and (a setting) its fixes on save.
//! - **oxlint:** the project's `oxlint --lsp` (1.29 and later): the same.
//! - **Biome:** the project's `biome lsp-proxy`: problems and fixes, and
//!   it formats (Reformat, format on save) in the TypeScript server's
//!   place.
//! - **oxfmt:** the project's `oxfmt --lsp`: it formats.
//!
//! None is installed by OxIDE: they are the project's (D-370's rule).

use std::path::{Path, PathBuf};

use oxide_workbench::language::{
    CommandRun, CommandsContribution, Companion, EditorCommand, FixAll, LanguageServer,
    standard_semantic_capture,
};
use oxide_workbench::settings::{SettingDef, Settings};
use serde_json::{Value, json};

const PAGE: &str = "Languages & Frameworks/JavaScript/Code Quality Tools";

pub const ESLINT: &str = "javascript.eslint.enabled";
pub const ESLINT_FIX: &str = "javascript.eslint.fix_on_save";
pub const OXLINT: &str = "javascript.oxlint.enabled";
pub const OXLINT_FIX: &str = "javascript.oxlint.fix_on_save";
pub const BIOME: &str = "javascript.biome.enabled";
pub const BIOME_FIX: &str = "javascript.biome.fix_on_save";
pub const OXFMT: &str = "javascript.oxfmt.enabled";
pub const PRETTIER: &str = "javascript.prettier.enabled";

/// What Prettier formats (D-911): the JavaScript family, and the other
/// files it knows, where the project uses it.
const PRETTIER_FILES: &[&str] = &[
    "css",
    "scss",
    "less",
    "json",
    "jsonc",
    "json5",
    "md",
    "markdown",
    "yaml",
    "yml",
    "html",
    "htm",
    "vue",
    "graphql",
    "gql",
    "hbs",
    "handlebars",
];

pub const ESLINT_KIND: &str = "source.fixAll.eslint";
pub const OXLINT_KIND: &str = "source.fixAll.oxc";
pub const BIOME_KIND: &str = "source.fixAll.biome";

pub fn settings() -> Vec<SettingDef> {
    let on = |key, title, help| SettingDef::bool(key, title, PAGE, true).help(help);
    let fix = |key, title| SettingDef::bool(key, title, PAGE, false);
    vec![
        on(
            ESLINT,
            "ESLint",
            "Where the project has ESLint installed and configured: its problems as you type and its fixes.",
        ),
        fix(ESLINT_FIX, "Run eslint --fix on save"),
        on(
            OXLINT,
            "oxlint",
            "Where the project has oxlint installed (1.29 or later): its problems as you type and its fixes.",
        ),
        fix(OXLINT_FIX, "Apply oxlint's fixes on save"),
        on(
            BIOME,
            "Biome",
            "Where the project has Biome installed: its problems and fixes, and it formats the files (Reformat Code, and on save when that's on).",
        ),
        fix(BIOME_FIX, "Apply Biome's safe fixes on save"),
        on(
            OXFMT,
            "oxfmt",
            "Where the project has oxfmt installed: it formats the files (after Biome, when a project has both).",
        ),
        on(
            PRETTIER,
            "Prettier",
            "Where the project has Prettier installed and configured (a .prettierrc, prettier.config.*, or `prettier` in package.json): it formats JavaScript, TypeScript, CSS, JSON, Markdown, YAML, HTML and Vue files, after Biome and oxfmt.",
        ),
    ]
}

/// The project's own copy of a tool: `node_modules/.bin/<name>` in the
/// server's folder or a folder above it (a workspace's hoisted one).
fn local_bin(root: &Path, name: &str) -> Option<PathBuf> {
    root.ancestors()
        .take(4)
        .map(|d| d.join("node_modules/.bin").join(name))
        .find(|p| p.is_file())
}

fn has_package(root: &Path, name: &str) -> bool {
    root.ancestors().take(4).any(|d| {
        d.join("node_modules")
            .join(name)
            .join("package.json")
            .is_file()
    })
}

const ESLINT_FLAT: &[&str] = &[
    "eslint.config.js",
    "eslint.config.mjs",
    "eslint.config.cjs",
    "eslint.config.ts",
    "eslint.config.mts",
    "eslint.config.cts",
];
const ESLINT_LEGACY: &[&str] = &[
    ".eslintrc",
    ".eslintrc.js",
    ".eslintrc.cjs",
    ".eslintrc.json",
    ".eslintrc.yml",
    ".eslintrc.yaml",
];

fn flat_config(root: &Path) -> bool {
    ESLINT_FLAT.iter().any(|f| root.join(f).is_file())
}

/// ESLint where it's installed and configured (a config file, or
/// `eslintConfig` in package.json).
fn eslint_wanted(root: &Path) -> bool {
    let configured = flat_config(root)
        || ESLINT_LEGACY.iter().any(|f| root.join(f).is_file())
        || std::fs::read_to_string(root.join("package.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .is_some_and(|v| v.get("eslintConfig").is_some());
    configured && has_package(root, "eslint")
}

fn oxlint_wanted(root: &Path) -> bool {
    local_bin(root, "oxlint").is_some()
}

fn biome_wanted(root: &Path) -> bool {
    local_bin(root, "biome").is_some()
}

fn oxfmt_wanted(root: &Path) -> bool {
    local_bin(root, "oxfmt").is_some()
}

fn never(_: &Path) -> bool {
    false
}

fn oxlint_launch(root: &Path) -> Option<(String, Vec<String>)> {
    Some((
        local_bin(root, "oxlint")?.to_string_lossy().into_owned(),
        vec!["--lsp".into()],
    ))
}

fn biome_launch(root: &Path) -> Option<(String, Vec<String>)> {
    Some((
        local_bin(root, "biome")?.to_string_lossy().into_owned(),
        vec!["lsp-proxy".into()],
    ))
}

fn oxfmt_launch(root: &Path) -> Option<(String, Vec<String>)> {
    Some((
        local_bin(root, "oxfmt")?.to_string_lossy().into_owned(),
        vec!["--lsp".into()],
    ))
}

/// ESLint's server's settings for a folder: VS Code's extension's, with
/// the folder, and flat configuration where the project has it.
fn eslint_settings_for(root: &Path) -> Option<Value> {
    Some(json!({
        "workspaceFolder": {
            "uri": format!("file://{}", root.display()),
            "name": root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        },
        "experimental": { "useFlatConfig": flat_config(root) },
        "useFlatConfig": flat_config(root),
    }))
}

/// oxc's logo, for oxlint's and oxfmt's servers in Language Services
/// (D-1125; `icons/README.md`).
const OXC_ICON: &[u8] = include_bytes!("../icons/oxc.svg");

fn base(
    command: &str,
    extensions: Vec<&'static str>,
    companion: Companion,
    wanted: fn(&Path) -> bool,
) -> LanguageServer {
    LanguageServer {
        language_id: "typescript",
        extensions,
        document_languages: vec![
            ("tsx", "typescriptreact"),
            ("js", "javascript"),
            ("mjs", "javascript"),
            ("cjs", "javascript"),
            ("jsx", "javascriptreact"),
        ],
        home_dirs: Vec::new(),
        program_for: None,
        launch_for: None,
        init_for: None,
        install_hint: None,
        command: command.into(),
        args: Vec::new(),
        npx_package: None,
        init_options: None,
        settings: json!({}),
        on_start: None,
        runtime_download: None,
        watch_files: oxide_workbench::language::FileWatch::Own,
        download: None,
        env: Vec::new(),
        reports_status: false,
        root_for: oxide_workbench::language::repository_root,
        semantic_capture: standard_semantic_capture,
        consent: None,
        companion: Some(companion),
        settings_for: None,
        icon: None,
        completion_detail: None,
        library_symbols: None,
        wanted: Some(wanted),
    }
}

/// The four servers, Biome before oxfmt (the first formatting companion
/// formats).
pub fn servers(extensions: Vec<&'static str>) -> Vec<LanguageServer> {
    let lint = |kind, on_save| Companion {
        diagnostics: true,
        formats: false,
        fix_all: Some(FixAll { kind, on_save }),
        on_demand: false,
        when_stopping: None,
    };
    vec![
        LanguageServer {
            args: vec!["--stdio"],
            npx_package: Some("vscode-langservers-extracted"),
            settings: json!({
                "validate": "on",
                "run": "onType",
                "format": false,
                "quiet": false,
                "onIgnoredFiles": "off",
                "rulesCustomizations": [],
                "useESLintClass": false,
                "nodePath": null,
                "workingDirectory": { "mode": "location" },
                "problems": { "shortenToSingleLine": false },
                "codeActionOnSave": { "enable": false, "mode": "all" },
                "codeAction": {
                    "disableRuleComment": { "enable": true, "location": "separateLine" },
                    "showDocumentation": { "enable": true }
                },
            }),
            settings_for: Some(eslint_settings_for),
            ..base(
                "vscode-eslint-language-server",
                extensions.clone(),
                lint(ESLINT_KIND, ESLINT_FIX),
                eslint_wanted,
            )
        },
        LanguageServer {
            launch_for: Some(oxlint_launch),
            icon: Some(OXC_ICON),
            ..base(
                "oxlint",
                extensions.clone(),
                lint(OXLINT_KIND, OXLINT_FIX),
                oxlint_wanted,
            )
        },
        LanguageServer {
            launch_for: Some(biome_launch),
            ..base(
                "biome",
                extensions.clone(),
                Companion {
                    diagnostics: true,
                    formats: true,
                    fix_all: Some(FixAll {
                        kind: BIOME_KIND,
                        on_save: BIOME_FIX,
                    }),
                    on_demand: false,
                    when_stopping: None,
                },
                biome_wanted,
            )
        },
        LanguageServer {
            launch_for: Some(oxfmt_launch),
            icon: Some(OXC_ICON),
            ..base(
                "oxfmt",
                extensions.clone(),
                Companion {
                    diagnostics: false,
                    formats: true,
                    fix_all: None,
                    on_demand: false,
                    when_stopping: None,
                },
                oxfmt_wanted,
            )
        },
        // Prettier, through OxIDE's own server for it (D-911).
        base(
            crate::tooling::typescript::prettier::COMMAND,
            extensions
                .into_iter()
                .chain(PRETTIER_FILES.iter().copied())
                .collect(),
            Companion {
                diagnostics: false,
                formats: true,
                fix_all: None,
                on_demand: false,
                when_stopping: None,
            },
            crate::tooling::typescript::prettier::wanted,
        ),
    ]
}

/// A tool turned off in Settings: its server not started.
pub fn configure(s: &Settings, server: &mut LanguageServer) {
    let key = match server.command.as_str() {
        "vscode-eslint-language-server" => ESLINT,
        "oxlint" => OXLINT,
        "biome" => BIOME,
        "oxfmt" => OXFMT,
        crate::tooling::typescript::prettier::COMMAND => PRETTIER,
        _ => return,
    };
    if !s.bool(key) {
        server.wanted = Some(never);
    }
}

/// Fix ESLint / oxlint / Biome Problems (IntelliJ's Fix ESLint Problems).
pub fn commands(extensions: Vec<&'static str>) -> CommandsContribution {
    let fix = |action, title, kind| EditorCommand {
        action: oxide_ui::kit::Action::new(action),
        title,
        keys: None,
        icon: None,
        toolbar: None,
        insert: false,
        run: CommandRun::Fix(kind),
        applies: None,
        menu: oxide_workbench::language::CommandMenu::None,
    };
    CommandsContribution {
        extensions,
        commands: vec![
            // A script's page in the browser (S19, IntelliJ's): the HTML
            // page in the project that loads it.
            EditorCommand {
                action: oxide_ui::kit::Action::new("javascript.openInBrowser"),
                title: "Open Page in Browser",
                keys: Some("alt+f2"),
                icon: None,
                toolbar: None,
                insert: false,
                run: CommandRun::BrowsePage(crate::run::page_of_script),
                applies: None,
                menu: oxide_workbench::language::CommandMenu::None,
            },
            fix("javascript.eslintFix", "Fix ESLint Problems", ESLINT_KIND),
            fix("javascript.oxlintFix", "Fix oxlint Problems", OXLINT_KIND),
            fix("javascript.biomeFix", "Fix Biome Problems", BIOME_KIND),
        ],
        hide_toolbar: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each starts only where the project has it; ESLint also needs its
    /// configuration; a tool turned off never starts.
    #[test]
    fn linters_start_where_the_project_uses_them() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-linters-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let bin = dir.join("node_modules/.bin");
        std::fs::create_dir_all(&bin).unwrap();
        let all = servers(vec!["ts"]);
        let wanted = |i: usize| (all[i].wanted.unwrap())(&dir);
        assert!(!wanted(0) && !wanted(1) && !wanted(2) && !wanted(3));
        for t in ["oxlint", "biome", "oxfmt"] {
            std::fs::write(bin.join(t), "").unwrap();
        }
        assert!(wanted(1) && wanted(2) && wanted(3));
        assert_eq!(
            (all[1].launch_for.unwrap())(&dir).unwrap().1,
            ["--lsp"],
            "oxlint's own server"
        );
        std::fs::create_dir_all(dir.join("node_modules/eslint")).unwrap();
        std::fs::write(dir.join("node_modules/eslint/package.json"), "{}").unwrap();
        assert!(!wanted(0), "installed but not configured");
        std::fs::write(dir.join("eslint.config.mjs"), "export default []").unwrap();
        assert!(wanted(0));
        assert_eq!(
            (all[0].settings_for.unwrap())(&dir).unwrap()["experimental"]["useFlatConfig"],
            true
        );
        // Turned off.
        let mut defs = oxide_workbench::settings::platform();
        defs.extend(settings());
        let mut s = Settings::new(defs);
        s.set(
            BIOME,
            Some(json!(false)),
            oxide_workbench::settings::Scope::Global,
        );
        let mut biome = all[2].clone();
        configure(&s, &mut biome);
        assert!(!(biome.wanted.unwrap())(&dir));
        // Biome formats before oxfmt.
        assert!(all[2].companion.unwrap().formats && all[3].companion.unwrap().formats);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
