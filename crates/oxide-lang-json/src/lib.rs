//! JSON (ADR 0006, D-328): its tree-sitter grammar with curated
//! highlighting (keys as properties), pairs folding and giving sticky
//! headers, keys as symbols (breadcrumbs, Structure). JSON with comments
//! (`.jsonc`) parses too. No tooling, so no profile.
//!
//! Its language server (D-329): VS Code's `vscode-json-language-server`
//! (npm `vscode-langservers-extracted`, run with `npx` when it isn't
//! installed), validating against JSON Schema: a file's `$schema`, and
//! SchemaStore's for well-known files, downloaded as needed (Settings ▸
//! Languages & Frameworks ▸ JSON turns it off). It completes and
//! describes keys from the schema too, and formats.

use oxide_workbench::language::{
    CommentContribution, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, ServerConfig, repository_root,
    standard_semantic_capture,
};
use oxide_workbench::settings::{SettingDef, Settings};
use serde_json::{Value, json};

const PAGE: &str = "Languages & Frameworks/JSON";

/// Well-known files and their SchemaStore schemas (the JSON server has no
/// catalog of its own; a file's `$schema` works for any other).
const SCHEMAS: &[(&[&str], &str)] = &[
    (
        &["package.json"],
        "https://www.schemastore.org/package.json",
    ),
    (
        &["tsconfig.json", "tsconfig.*.json"],
        "https://www.schemastore.org/tsconfig.json",
    ),
    (
        &["jsconfig.json", "jsconfig.*.json"],
        "https://www.schemastore.org/jsconfig.json",
    ),
    (
        &[".eslintrc", ".eslintrc.json"],
        "https://www.schemastore.org/eslintrc.json",
    ),
    (
        &[".prettierrc", ".prettierrc.json"],
        "https://www.schemastore.org/prettierrc.json",
    ),
    (
        &[".babelrc", ".babelrc.json", "babel.config.json"],
        "https://www.schemastore.org/babelrc.json",
    ),
    (
        &["composer.json"],
        "https://www.schemastore.org/composer.json",
    ),
    (
        &["renovate.json", ".renovaterc", ".renovaterc.json"],
        "https://www.schemastore.org/renovate.json",
    ),
    (&["lerna.json"], "https://www.schemastore.org/lerna.json"),
    (&["turbo.json"], "https://turbo.build/schema.json"),
];

fn schemas() -> Value {
    Value::Array(
        SCHEMAS
            .iter()
            .map(|(files, url)| json!({ "fileMatch": files, "url": url }))
            .collect(),
    )
}

fn configure(s: &Settings, server: &mut LanguageServer) {
    let on = s.bool("json.schemas.enabled");
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({ "json": {
            "validate": { "enable": on },
            "schemas": if on { schemas() } else { json!([]) },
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
        LanguageContributions {
            // New ▸ in the project view (D-426).
            new_files: vec![
                oxide_workbench::language::NewFileType {
                    title: "JSON File",
                    extension: "json",
                },
            ],
            grammars: vec![GrammarContribution {
                names: vec!["json", "jsonc"],
                extensions: vec!["json", "jsonc", "ipynb"],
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
                // It downloads schemas itself and formats.
                init_options: Some(json!({
                    "provideFormatter": true,
                    "handledSchemaProtocols": ["file", "http", "https"],
                })),
                settings: json!({
                    "json": {
                        "validate": { "enable": true },
                        "format": { "enable": true },
                        "schemas": schemas(),
                        "schemaDownload": { "enable": true },
                    },
                    "http": { "proxyStrictSSL": true },
                }),
                on_start: None,
                runtime_download: None,
                watch_files: false,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: repository_root,
                semantic_capture: standard_semantic_capture,
                consent: None,
                companion: None,
                settings_for: None,
                library_symbols: None,
            }],
            settings: vec![
                SettingDef::bool("json.schemas.enabled", "Validate against JSON schemas", PAGE, true)
                    .help("A file's `$schema`, and SchemaStore's for well-known files (package.json, tsconfig.json…), downloaded when needed. Checks and completes keys and values."),
            ],
            server_config: vec![ServerConfig {
                language: "json",
                apply: configure,
            }],
            // JSON files whose names don't say so, and JSON with comments
            // by its usual names (D-396, PLAN.md §2.16).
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
            ],
            // Only JSON with comments has them.
            comments: vec![CommentContribution {
                extensions: vec!["jsonc"],
                line: Some("//"),
                block: Some(("/*", "*/")),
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
