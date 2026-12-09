//! Windows batch files (D-530): tree-sitter-batch
//! with its query, labels as symbols, `REM` comments and our own icon.
//! No language server.

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["bat", "cmd"];
/// Files that are Batch by name.
const NAMES: &[&str] = &[];

fn icon() -> oxide_render::Icon {
    oxide_render::Icon::from_svg(include_bytes!("../icons/batch.svg"))
        .expect("bundled icon is valid SVG")
}

pub struct Batch;

impl Language for Batch {
    fn id(&self) -> &'static str {
        "batch"
    }

    fn name(&self) -> &'static str {
        "Batch"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            grammars: vec![GrammarContribution {
                names: vec!["batch", "bat", "cmd"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "bat",
                names: NAMES.to_vec(),
                interpreters: vec![],
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("REM "),
                block: None,
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: NAMES.to_vec(),
                extensions: EXTENSIONS.to_vec(),
                icon: icon(),
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("Batch", tree_sitter_batch::LANGUAGE.into(), HIGHLIGHTS)?
            .with_symbols(&[("label", "")]),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Batch.contributions().grammars {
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
    fn highlights() {
        let src = "@echo off\nREM Builds it.\nset NAME=world\nif \"%NAME%\"==\"\" goto :end\necho Hello %NAME%\n:end\n";
        let all = spans(src);
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("REM Builds it."), Some("comment"), "{all:?}");
        assert_eq!(cap("echo"), Some("function"), "{all:?}");
        assert!(all.iter().any(|(_, c)| c == "keyword"), "{all:?}");
        assert_eq!(symbols(src).len(), 1, "the label");
    }
}
