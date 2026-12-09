//! HTTP request files (D-531): `.http` and `.rest`
//! files as IntelliJ's HTTP Client and VS Code's REST Client write them,
//! with rest-nvim's tree-sitter-http (vendored, D-400): requests and their
//! headers, variables and `{{ }}` templates, responses, `###` separators;
//! JSON, XML and GraphQL bodies in their languages; requests as symbols;
//! `#` and `//` comments; our own icon.
//!
//! IntelliJ's HTTP Client (S12): requests run from the gutter's ▶ and the
//! toolbar's Run All, in the process through `oxide-net` (`run.rs`,
//! D-801), their answers in the Run window and the history; environments
//! and variables (`client/`); the toolbar, Compare with Previous, cURL
//! both ways (`editor.rs`, D-802 to D-804); completion, hover and Go to
//! Declaration from its own in-process server (`server.rs`, D-805);
//! response handler and pre-request scripts in JavaScript, run by Boa in
//! a WebAssembly sandbox (`scripts.rs`, `scripts/`, D-830, D-833).

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
    RunnablesContribution,
};

pub mod cli;
pub mod client;
/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod editor;
pub mod endpoints;
pub mod headers;
pub mod live_templates;
pub mod move_requests;
pub mod openapi;
pub mod reformat;
pub mod run;
pub mod scripts;
pub mod server;
pub mod streams;

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const INJECTIONS: &str = include_str!("../queries/injections.scm");
const EXTENSIONS: &[&str] = &["http", "rest"];

unsafe extern "C" {
    fn tree_sitter_http() -> *const ();
}

/// The vendored parser (D-400, `grammar/http/README.md`).
pub(crate) const LANGUAGE: tree_sitter_language::LanguageFn =
    // SAFETY: the generated parser's entry point, returning its static
    // `TSLanguage`, as every grammar crate wraps it.
    unsafe { tree_sitter_language::LanguageFn::from_raw(tree_sitter_http) };

pub(crate) fn icon() -> oxide_render::Icon {
    oxide_render::Icon::from_svg(include_bytes!("../icons/http.svg"))
        .expect("bundled icon is valid SVG")
}

pub struct Http;

impl Language for Http {
    fn id(&self) -> &'static str {
        "http"
    }

    fn name(&self) -> &'static str {
        "HTTP Request"
    }

    fn contributions(&self) -> LanguageContributions {
        // Its server is OxIDE's own, run in process (D-805).
        oxide_lsp::register_in_process(server::COMMAND, server::serve);
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            language_servers: vec![oxide_workbench::language::LanguageServer {
                language_id: "http",
                extensions: EXTENSIONS.to_vec(),
                command: server::COMMAND.into(),
                args: Vec::new(),
                npx_package: None,
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                init_options: None,
                settings: serde_json::json!({}),
                on_start: None,
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: |f| {
                    oxide_workbench::language::repository_root(f)
                        .or_else(|| f.parent().map(std::path::Path::to_path_buf))
                },
                // `<> file` references as links (D-801).
                semantic_capture: |ty, m| match ty {
                    "responseReference" => Some("markup.link.url"),
                    // Scripts' comments (the grammar doesn't read them).
                    "scriptComment" => Some("comment"),
                    _ => oxide_workbench::language::standard_semantic_capture(ty, m),
                },
                consent: None,
                companion: None,
                settings_for: None,
                icon: None,
                completion_detail: None,
                library_symbols: None,
                wanted: None,
            }],
            runnables: vec![RunnablesContribution {
                language: "http",
                extensions: EXTENSIONS.to_vec(),
                find: Arc::new(run::runnables),
            }],
            config_types: vec![run::config_type()],
            gutter_links: vec![editor::links()],
            // Endpoints' requests (D-914).
            endpoint_actions: crate::endpoints::actions(),
            // OpenAPI specifications' paths, as endpoints (S26).
            endpoints: vec![openapi::contribution()],
            live_templates: vec![live_templates::contribution()],
            editor_toolbars: vec![editor::toolbars()],
            pastes: vec![editor::pastes()],
            commands: vec![editor::commands()],
            docs: vec![
                oxide_workbench::docs::page("http-client", include_str!("../docs/http-client.md"))
                    .with_screenshots(crate::doc_shots::SCREENSHOTS),
            ],
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "HTTP Request",
                extension: "http",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["http", "rest"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("#"),
                block: None,
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: Vec::new(),
                extensions: EXTENSIONS.to_vec(),
                icon: icon(),
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("HTTP Request", LANGUAGE.into(), HIGHLIGHTS)?
        .with_folds(
            &["section", "json_body", "xml_body", "graphql_body"],
            &["comment"],
        )
        .with_symbols(&[("request", "")])
        .with_injections(INJECTIONS)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Http.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// WebSocket and GraphQL requests' methods are keywords too.
    #[test]
    fn stream_methods_highlight() {
        for src in [
            "WEBSOCKET ws://localhost:8080/ws\n",
            "GRAPHQL http://x/graphql\n\nquery { me }\n",
        ] {
            let rope = Rope::from_str(src);
            let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
            let spans = doc.highlight_lines(&rope, 0..1);
            let names: Vec<(String, String)> = spans[0]
                .iter()
                .map(|s| {
                    (
                        src[s.bytes.clone()].to_string(),
                        doc.grammar().capture_names()[s.capture as usize].to_string(),
                    )
                })
                .collect();
            assert_eq!(
                names.first().map(|(_, c)| c.as_str()),
                Some("keyword"),
                "{src}: {names:?}"
            );
        }
    }

    #[test]
    fn highlights_and_symbols() {
        let src = "@host = https://api.example.org\n\n### Get the user\nGET {{host}}/users/1 HTTP/1.1\nAccept: application/json\n\n### Make one\nPOST {{host}}/users\nContent-Type: application/json\n\n{\n  \"name\": \"Ada\"\n}\n";
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        assert!(!doc.tree().unwrap().root_node().has_error(), "parses");
        let rows = rope.len_lines();
        let all: Vec<(String, String)> = doc
            .highlight_lines(&rope, 0..rows)
            .iter()
            .enumerate()
            .flat_map(|(row, spans)| {
                let line = rope.line(row).to_string();
                spans
                    .iter()
                    .map(|s| {
                        (
                            line[s.bytes.clone()].to_string(),
                            doc.grammar().capture_names()[s.capture as usize].to_string(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("GET"), Some("keyword"), "{all:?}");
        assert_eq!(cap("POST"), Some("keyword"), "{all:?}");
        assert_eq!(cap("Accept"), Some("property"), "{all:?}");
        assert_eq!(cap("HTTP/1.1"), Some("constant"), "{all:?}");
        assert!(all.iter().any(|(_, c)| c == "comment"), "{all:?}");
        let symbols = doc.symbol_children(&rope, None);
        assert_eq!(
            symbols.len(),
            2,
            "{:?}",
            symbols.iter().map(|s| &s.label).collect::<Vec<_>>()
        );
    }
}
