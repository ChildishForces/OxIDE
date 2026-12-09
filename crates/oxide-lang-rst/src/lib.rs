//! reStructuredText (D-530): tree-sitter-rst with
//! our own query (it ships none) in Markdown's markup colours, section
//! titles as symbols, directives and literal blocks folding, `.. ` comments,
//! code in `code-block` directives highlighted in its language, our own
//! icon, and esbonio (Sphinx's server) where it's installed.

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const INJECTIONS: &str = include_str!("../queries/injections.scm");
const EXTENSIONS: &[&str] = &["rst", "rest"];
/// Files that are reStructuredText by name.
const NAMES: &[&str] = &[];

fn icon() -> oxide_render::Icon {
    oxide_render::Icon::from_svg(include_bytes!("../icons/rst.svg"))
        .expect("bundled icon is valid SVG")
}

pub struct Rst;

impl Language for Rst {
    fn id(&self) -> &'static str {
        "restructuredtext"
    }

    fn name(&self) -> &'static str {
        "reStructuredText"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // Prose (D-583): brackets and backticks, no `"`.
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                EXTENSIONS.to_vec(),
                &['`'],
            )],
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "reStructuredText File",
                extension: "rst",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["rst", "restructuredtext", "rest"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "rst",
                names: NAMES.to_vec(),
                interpreters: vec![],
            }],
            language_servers: vec![LanguageServer {
                language_id: "restructuredtext",
                extensions: EXTENSIONS.to_vec(),
                command: "esbonio".into(),
                args: vec!["server"],
                npx_package: None,
                document_languages: Vec::new(),
                home_dirs: vec![".local/bin", ".cargo/bin", "go/bin"],
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: Some(
                    "install it from Settings ▸ Components, or pip install esbonio (Sphinx's language server)",
                ),
                init_options: None,
                settings: serde_json::json!({}),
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
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some(".. "),
                block: None,
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: NAMES.to_vec(),
                extensions: EXTENSIONS.to_vec(),
                icon: icon(),
            }],
            components: vec![oxide_workbench::components::Component {
                id: "esbonio",
                name: "esbonio",
                description: "reStructuredText's (Sphinx's) language server",
                language: "reStructuredText",
                command: "esbonio",
                // Installed with uv (Python's bundle, D-575) into OxIDE's
                // folder; uv brings the Python it runs on.
                source: oxide_workbench::components::Source::Command {
                    program: "uv",
                    args: vec!["tool", "install", "--upgrade", "--force", "esbonio"],
                    env: vec![("UV_TOOL_BIN_DIR", "{bin}")],
                },
                home: "https://github.com/swyddfa/esbonio",
                requires: vec!["uv"],
                ..Default::default()
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new(
        "reStructuredText",
        tree_sitter_rst::LANGUAGE.into(),
        HIGHLIGHTS,
    )?
    .with_folds(
        &[
            "directive",
            "literal_block",
            "bullet_list",
            "enumerated_list",
            "field_list",
        ],
        &["comment"],
    )
    .with_symbols(&[("section", "")])
    .with_injections(INJECTIONS)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Rst.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    pub(crate) fn spans(src: &str) -> Vec<(String, String)> {
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        assert!(
            !doc.tree().unwrap().root_node().has_error(),
            "parses: {src}"
        );
        let rows = rope.len_lines();
        let lines = doc.highlight_lines(&rope, 0..rows);
        lines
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
            .collect()
    }

    pub(crate) fn symbols(src: &str) -> Vec<String> {
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        doc.symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect()
    }

    #[test]
    fn highlights_and_symbols() {
        let src = "Title\n=====\n\nSome *emphasis*, **strong** and ``code``, a `link <https://x.org>`_.\n\n.. note::\n\n   Careful.\n\n.. code-block:: python\n\n   print(1)\n\n.. a comment\n\nSecond\n------\n";
        let all = spans(src);
        let cap = |t: &str| {
            all.iter()
                .find(|(x, _)| x.trim() == t)
                .map(|(_, c)| c.as_str())
        };
        assert_eq!(cap("Title"), Some("markup.heading"), "{all:?}");
        assert_eq!(cap("*emphasis*"), Some("markup.italic"), "{all:?}");
        assert_eq!(cap("**strong**"), Some("markup.strong"), "{all:?}");
        assert_eq!(cap("``code``"), Some("markup.raw"), "{all:?}");
        assert_eq!(cap("note::"), Some("keyword"), "{all:?}");
        let s = symbols(src);
        assert_eq!(s.len(), 2, "{s:?}");
    }
}
