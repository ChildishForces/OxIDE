//! TOML (ADR 0006, D-328): its tree-sitter grammar with curated
//! highlighting (keys as properties, table names as IntelliJ shows them),
//! tables folding and giving sticky headers, tables as symbols
//! (breadcrumbs, Structure), `#` comments. No tooling, so no profile.
//!
//! Its language server (D-330): taplo (`taplo lsp stdio`; from `cargo
//! install taplo-cli --features lsp` or a release, as npm's build has no
//! LSP), validating and completing against SchemaStore's schemas for
//! well-known files (`Cargo.toml`, `pyproject.toml`, …; `SCHEMAS`) and a
//! file's `#:schema` comment,
//! and formatting. Settings ▸ Languages & Frameworks ▸ TOML turns the
//! schemas off.

use oxide_workbench::language::{
    CommentContribution, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, ServerConfig, repository_root,
    standard_semantic_capture,
};
use oxide_workbench::settings::{SettingDef, Settings};
use serde_json::json;

const PAGE: &str = "Languages & Frameworks/TOML";
/// Well-known files (as regexes on the document's URI, taplo's
/// associations) and their SchemaStore schemas. Taplo 0.10 can't read
/// SchemaStore's catalog any more (its format moved on), so they're listed
/// here, as for JSON.
const SCHEMAS: &[(&str, &str)] = &[
    (r".*/Cargo\.toml$", "https://www.schemastore.org/cargo.json"),
    (
        r".*/\.cargo/config(\.toml)?$",
        "https://www.schemastore.org/cargo-config.json",
    ),
    (
        r".*/Makefile\.toml$",
        "https://www.schemastore.org/cargo-make.json",
    ),
    (
        r".*/rust-toolchain\.toml$",
        "https://www.schemastore.org/rust-toolchain.json",
    ),
    (
        r".*/\.?rustfmt\.toml$",
        "https://www.schemastore.org/rustfmt.json",
    ),
    (
        r".*/\.?taplo\.toml$",
        "https://www.schemastore.org/taplo.json",
    ),
    (
        r".*/_?\.?typos\.toml$",
        "https://raw.githubusercontent.com/crate-ci/typos/master/config.schema.json",
    ),
    (
        r".*/\.?cliff\.toml$",
        "https://www.schemastore.org/git-cliff.json",
    ),
    (
        r".*/pyproject\.toml$",
        "https://raw.githubusercontent.com/SchemaStore/schemastore/master/src/schemas/json/pyproject.json",
    ),
    (
        r".*/\.?ruff\.toml$",
        "https://www.schemastore.org/ruff.json",
    ),
    (
        r".*/uv\.toml$",
        "https://raw.githubusercontent.com/SchemaStore/schemastore/master/src/schemas/json/uv.json",
    ),
    (r".*/fly\.toml$", "https://www.schemastore.org/fly.json"),
    (
        r".*/bunfig\.toml$",
        "https://www.schemastore.org/bunfig.json",
    ),
    (
        r".*/wrangler\.toml$",
        "https://www.unpkg.com/wrangler/config-schema.json",
    ),
    (
        r".*/starship\.toml$",
        "https://starship.rs/config-schema.json",
    ),
];

fn associations() -> serde_json::Value {
    SCHEMAS
        .iter()
        .map(|(re, url)| (re.to_string(), json!(url)))
        .collect()
}
/// The section taplo asks `workspace/configuration` for (VS Code's
/// Even Better TOML's, its default).
const SECTION: &str = "evenBetterToml";

fn configure(s: &Settings, server: &mut LanguageServer) {
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({ SECTION: { "schema": { "enabled": s.bool("toml.schemas.enabled") } } }),
    );
}

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");

pub struct Toml;

impl Language for Toml {
    fn id(&self) -> &'static str {
        "toml"
    }

    fn name(&self) -> &'static str {
        "TOML"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // What types in pairs (D-583).
            pairs: vec![
                oxide_workbench::language::PairsContribution::quotes(vec!["toml"], &['"', '\'']),
            ],
            // New ▸ in the project view (D-426).
            new_files: vec![
                oxide_workbench::language::NewFileType {
                    title: "TOML File",
                    extension: "toml",
                },
            ],
            grammars: vec![GrammarContribution {
                names: vec!["toml"],
                extensions: vec!["toml"],
                make: std::sync::Arc::new(grammar),
            }],
            language_servers: vec![LanguageServer {
                language_id: "toml",
                extensions: vec!["toml"],
                command: "taplo".into(),
                args: vec!["lsp", "stdio"],
                npx_package: None,
                document_languages: Vec::new(),
                home_dirs: vec![".cargo/bin"],
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                init_options: Some(json!({ "configurationSection": SECTION })),
                settings: json!({ SECTION: {
                    "schema": {
                        "enabled": true,
                        "catalogs": [],
                        "associations": associations(),
                    },
                    // A project's `taplo.toml` / `.taplo.toml` applies.
                    "taplo": { "configFile": { "enabled": true } },
                    "formatter": {},
                } }),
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
            settings: vec![
                SettingDef::bool("toml.schemas.enabled", "Validate against JSON schemas", PAGE, true)
                    .help("SchemaStore's for well-known files (Cargo.toml, pyproject.toml, rustfmt.toml…) and a file's `#:schema` comment, downloaded when needed. Checks and completes keys and values."),
            ],
            server_config: vec![ServerConfig {
                language: "toml",
                apply: configure,
            }],
            // TOML files whose names don't say so (D-396).
            file_types: vec![FileTypeContribution {
                extension: "toml",
                names: vec![
                    "Cargo.lock",
                    "rust-toolchain",
                    "poetry.lock",
                    "uv.lock",
                    "pdm.lock",
                    "Pipfile",
                ],
                interpreters: Vec::new(),
            }],
            comments: vec![CommentContribution {
                extensions: vec!["toml"],
                line: Some("#"),
                block: None,
                line_wrap: None,
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    let tables = &["table", "table_array_element"];
    Ok(
        oxide_syntax::Grammar::new("TOML", tree_sitter_toml_ng::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(tables)
            .with_folds(&[], &["comment"])
            .with_symbols(&[("table", ""), ("table_array_element", "")]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Toml.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}

#[cfg(test)]
mod symbol_tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    /// Tables are symbols named by their header line alone.
    #[test]
    fn tables_are_symbols() {
        let text = "[package]\nname = \"x\"\n\n[[bin]]\nname = \"y\"\n";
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
        assert_eq!(top, ["[package]", "[[bin]]"]);
    }
}
