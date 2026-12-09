//! YAML (ADR 0006, D-328): its tree-sitter grammar with curated
//! highlighting (keys as properties), mapping pairs and list items folding
//! and giving sticky headers, keys as symbols (breadcrumbs, Structure),
//! `#` comments. No tooling, so no profile.
//!
//! Its language server (D-329): Red Hat's `yaml-language-server` (npm,
//! run with `npx` when it isn't installed): validation, completion, hover
//! and formatting, with SchemaStore's schemas for well-known files (GitHub
//! workflows, Docker Compose…) from its catalog, downloaded as needed
//! (Settings ▸ Languages & Frameworks ▸ YAML turns that off).

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod tooling;

use oxide_workbench::language::{
    CommentContribution, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, ServerConfig, repository_root,
    standard_semantic_capture,
};
use oxide_workbench::settings::{SettingDef, Settings};
use serde_json::json;

const PAGE: &str = "Languages & Frameworks/YAML";
const CATALOG: &str = "https://www.schemastore.org/api/json/catalog.json";

fn configure(s: &Settings, server: &mut LanguageServer) {
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({ "yaml": { "schemaStore": {
            "enable": s.bool("yaml.schema_store"),
            "url": CATALOG,
        } } }),
    );
}

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");

pub struct Yaml;

impl Language for Yaml {
    fn profiles(&self) -> Vec<Box<dyn oxide_workbench::profile::LanguageProfile>> {
        vec![Box::new(tooling::ci::CiProfile)]
    }

    fn id(&self) -> &'static str {
        "yaml"
    }

    fn name(&self) -> &'static str {
        "YAML"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // What types in pairs (D-583).
            pairs: vec![
                oxide_workbench::language::PairsContribution::quotes(vec!["yaml", "yml"], &['"', '\'']),
            ],
            // New ▸ in the project view (D-426).
            new_files: vec![
                oxide_workbench::language::NewFileType {
                    title: "YAML File",
                    extension: "yaml",
                },
            ],
            // New ▸ GitHub Workflow (S24).
            new_items: vec![oxide_workbench::language::NewItem {
                title: "GitHub Workflow",
                icon_for: "ci.yml",
                hint: "Workflow name",
                kinds: Vec::new(),
                create: tooling::ci::new_workflow,
            }],
            grammars: vec![GrammarContribution {
                names: vec!["yaml", "yml"],
                extensions: vec!["yaml", "yml"],
                make: std::sync::Arc::new(grammar),
            }],
            language_servers: vec![LanguageServer {
                language_id: "yaml",
                extensions: vec!["yaml", "yml"],
                command: "yaml-language-server".into(),
                args: vec!["--stdio"],
                npx_package: Some("yaml-language-server"),
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                init_options: None,
                // Asked for by section (`yaml`, `http`, `editor`).
                settings: json!({
                    "yaml": {
                        "validate": true,
                        "hover": true,
                        "completion": true,
                        "format": { "enable": true },
                        "keyOrdering": false,
                        "schemaStore": { "enable": true, "url": CATALOG },
                    },
                    "http": { "proxyStrictSSL": true },
                    "editor": { "tabSize": 2 },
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
            settings: vec![
                SettingDef::bool("yaml.schema_store", "Use SchemaStore's schemas", PAGE, true)
                    .help("Validates and completes well-known files (GitHub workflows, Docker Compose…) with SchemaStore's schemas, downloaded when needed."),
            ],
            server_config: vec![ServerConfig {
                language: "yaml",
                apply: configure,
            }],
            // YAML files whose names don't say so (D-396).
            file_types: vec![FileTypeContribution {
                extension: "yaml",
                names: vec![".clang-format", ".clang-tidy", ".yamllint", "_clang-format"],
                interpreters: Vec::new(),
            }],
            comments: vec![CommentContribution {
                extensions: vec!["yaml", "yml"],
                line: Some("#"),
                block: None,
                line_wrap: None,
            }],
            docs: vec![
                oxide_workbench::docs::page("lang-yaml", include_str!("../docs/yaml.md"))
                    .with_screenshots(crate::doc_shots::SCREENSHOTS),
            ],
            ..Default::default()
        }
    }
}

const INJECTIONS: &str = include_str!("../queries/injections.scm");

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("YAML", tree_sitter_yaml::LANGUAGE.into(), HIGHLIGHTS)?
        .with_scopes(&["block_mapping_pair", "block_sequence_item"])
        .with_folds(&[], &["comment"])
        .with_symbols(&[("block_mapping_pair", "")])
        // Shell in CI files' commands (S24).
        .with_injections(INJECTIONS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Yaml.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}

#[cfg(test)]
mod symbol_tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    #[test]
    fn keys_are_symbols() {
        let text = "services:\n  api:\n    image: \"todo\"\n'volumes':\n  data: null\n";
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
        assert_eq!(top, ["services", "volumes"], "quotes off");
        let at = text.find("todo").unwrap();
        let path: Vec<String> = doc
            .symbols_at(&rope, at)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(path, ["services", "api", "image"]);
    }
}
