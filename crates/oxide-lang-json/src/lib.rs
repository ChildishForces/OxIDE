//! JSON (ADR 0006, D-328): its tree-sitter grammar with curated
//! highlighting (keys as properties), pairs folding and giving sticky
//! headers, keys as symbols (breadcrumbs, Structure). JSON with comments
//! (`.jsonc`) parses too. No tooling, so no profile.
//!
//! Its language server (D-329): VS Code's `vscode-json-language-server`
//! (npm `vscode-langservers-extracted`, run with `npx` when it isn't
//! installed), validating against JSON Schema: a file's `$schema`, the
//! project's mappings and SchemaStore's whole catalog (D-906), downloaded
//! as needed (Settings ▸ Languages & Frameworks ▸ JSON). The status bar
//! says which schema the file has and chooses another. It completes and
//! describes keys from the schema too, and formats.

use oxide_workbench::language::{
    CommentContribution, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, ServerConfig, repository_root,
    standard_semantic_capture,
};
use oxide_workbench::settings::{SettingDef, Settings};
use serde_json::json;

const PAGE: &str = "Languages & Frameworks/JSON";

mod content;
/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
mod schemas;

/// The language's settings (Settings ▸ Languages & Frameworks ▸ JSON).
pub(crate) fn settings() -> Vec<SettingDef> {
    vec![
        SettingDef::bool("json.schemas.enabled", "Validate against JSON schemas", PAGE, true)
            .help("A file's `$schema`, the project's mappings below, and SchemaStore's catalog: checks and completes keys and values, downloading schemas when needed."),
        SettingDef::bool(schemas::CATALOG, "Use SchemaStore's catalog", PAGE, true)
            .help("SchemaStore's schemas for some 700 kinds of JSON file (package.json, tsconfig.json, GitHub's and many tools' configuration), by file name. A copy comes with OxIDE and is refreshed from schemastore.org once a week."),
        SettingDef::list(
            schemas::MAPPINGS,
            "JSON schema mappings",
            PAGE,
            oxide_ui::kit::widgets::ListItems::Text,
        )
        .per_project()
        .help("A line each: `pattern -> schema`. The pattern is a file's path from the project's folder or a glob (`config/*.json`); the schema a URL, a path from the project's folder, or `none`. They come before SchemaStore's. The status bar's JSON widget adds them for the file you're in."),
    ]
}

fn configure(s: &Settings, server: &mut LanguageServer) {
    let on = s.bool("json.schemas.enabled");
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({ "json": {
            "validate": { "enable": on },
            "schemas": if on { schemas::server_schemas(s) } else { json!([]) },
            "schemaDownload": { "enable": on },
        } }),
    );
}

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");

pub struct Json;

impl Language for Json {
    fn id(&self) -> &'static str {
        "json"
    }

    fn name(&self) -> &'static str {
        "JSON"
    }

    fn contributions(&self) -> LanguageContributions {
        // Schemas' text, read for the server (S25).
        oxide_lsp::register_client_request(content::METHOD, content::answer);
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "JSON File",
                extension: "json",
            }],
            grammars: vec![GrammarContribution {
                // JSON5 (S19): highlighted as JSON with comments; the JSON
                // server doesn't take its syntax, so it isn't sent there.
                names: vec!["json", "jsonc", "json5"],
                extensions: vec!["json", "jsonc", "ipynb", "json5"],
                make: std::sync::Arc::new(grammar),
            }],
            language_servers: vec![LanguageServer {
                language_id: "json",
                extensions: vec!["json", "jsonc", "ipynb"],
                command: "vscode-json-language-server".into(),
                args: vec!["--stdio"],
                npx_package: Some("vscode-langservers-extracted"),
                // JSON with comments is its own language to the server, so
                // comments aren't errors.
                document_languages: vec![("jsonc", "jsonc")],
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                // It asks OxIDE for every schema (S25: `content`, so
                // IntelliJ's HTML descriptions show), and formats.
                init_options: Some(json!({
                    "provideFormatter": true,
                    "handledSchemaProtocols": [],
                })),
                settings: json!({
                    "json": {
                        "validate": { "enable": true },
                        "format": { "enable": true },
                        "schemas": json!([]),
                        "schemaDownload": { "enable": true },
                    },
                    "http": { "proxyStrictSSL": true },
                }),
                on_start: None,
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: repository_root,
                semantic_capture: standard_semantic_capture,
                consent: None,
                companion: None,
                settings_for: None,
                icon: None,
                completion_detail: None,
                library_symbols: None,
                wanted: None,
            }],
            settings: settings(),
            // The status bar's JSON schema widget (D-906).
            file_status: vec![schemas::file_status()],
            docs: vec![
                oxide_workbench::docs::page("lang-json", include_str!("../docs/json.md"))
                    .with_screenshots(crate::doc_shots::SCREENSHOTS),
            ],
            server_config: vec![ServerConfig {
                language: "json",
                apply: configure,
            }],
            // JSON files whose names don't say so, and JSON with comments
            // by its usual names (D-396).
            file_types: vec![
                FileTypeContribution {
                    extension: "json",
                    names: vec![
                        "Package.resolved",
                        ".babelrc",
                        ".eslintrc",
                        ".prettierrc",
                        ".stylelintrc",
                        ".jshintrc",
                        ".swcrc",
                        ".watchmanconfig",
                        "composer.lock",
                        "Pipfile.lock",
                        "flake.lock",
                        "deno.lock",
                    ],
                    interpreters: Vec::new(),
                },
                FileTypeContribution {
                    extension: "jsonc",
                    names: vec![
                        "tsconfig.json",
                        "jsconfig.json",
                        "tsconfig.base.json",
                        "tsconfig.app.json",
                        "tsconfig.node.json",
                        "tsconfig.lib.json",
                        "tsconfig.spec.json",
                        "tsconfig.build.json",
                        "devcontainer.json",
                        ".devcontainer.json",
                        "deno.json",
                        "biome.json",
                    ],
                    interpreters: Vec::new(),
                },
                // Bun's text lockfile is JSON with trailing commas, which
                // the JSON server would flag at every entry; JSON5 reads it
                // without (D-1119).
                FileTypeContribution {
                    extension: "json5",
                    names: vec!["bun.lock"],
                    interpreters: Vec::new(),
                },
            ],
            // Only JSON with comments has them.
            comments: vec![CommentContribution {
                extensions: vec!["jsonc", "json5"],
                line: Some("//"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("JSON", tree_sitter_json::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(&["pair"])
            .with_symbols(&[("pair", "")]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Json.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// Bun's text lockfile opens as JSON5: JSON's, without the server
    /// flagging its trailing commas.
    #[test]
    fn bun_lock_is_json5() {
        oxide_workbench::language::register_file_types(Json.contributions().file_types);
        let ext = oxide_workbench::language::file_ext(std::path::Path::new("/p/bun.lock"));
        assert_eq!(ext.as_deref(), Some("json5"));
        assert!(
            Json.contributions().grammars[0]
                .extensions
                .contains(&"json5")
        );
        assert!(
            !Json.contributions().language_servers[0]
                .extensions
                .contains(&"json5")
        );
    }
}

#[cfg(test)]
mod symbol_tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    /// Keys are symbols named without their quotes, nested as the file
    /// is; a key's caret shows its path (breadcrumbs).
    #[test]
    fn keys_are_symbols() {
        let text = "{\n  \"name\": \"x\",\n  \"scripts\": {\n    \"build\": \"vite\"\n  }\n}\n";
        let rope = Rope::from_str(text);
        let doc = SyntaxDoc::new(
            Arc::new(super::grammar().unwrap()),
            &Languages::default(),
            &rope,
        );
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(top, ["name", "scripts"]);
        let at = text.find("vite").unwrap();
        let path: Vec<String> = doc
            .symbols_at(&rope, at)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(path, ["scripts", "build"]);
    }
}
