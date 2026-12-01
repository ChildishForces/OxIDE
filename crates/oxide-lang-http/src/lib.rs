//! HTTP request files (D-531, PLAN.md §2.16 group 4): `.http` and `.rest`
//! files as IntelliJ's HTTP Client and VS Code's REST Client write them,
//! with rest-nvim's tree-sitter-http (vendored, D-400): requests and their
//! headers, variables and `{{ }}` templates, responses, `###` separators;
//! JSON, XML and GraphQL bodies in their languages; requests as symbols;
//! `#` and `//` comments; our own icon. No server; requests don't run yet.

use std::sync::Arc;

pub mod client;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const INJECTIONS: &str = include_str!("../queries/injections.scm");
const EXTENSIONS: &[&str] = &["http", "rest"];

unsafe extern "C" {
    fn tree_sitter_http() -> *const ();
}

/// The vendored parser (D-400, `grammar/http/README.md`).
const LANGUAGE: tree_sitter_language::LanguageFn =
    // SAFETY: the generated parser's entry point, returning its static
    // `TSLanguage`, as every grammar crate wraps it.
    unsafe { tree_sitter_language::LanguageFn::from_raw(tree_sitter_http) };

fn icon() -> oxide_render::Icon {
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
        LanguageContributions {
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
