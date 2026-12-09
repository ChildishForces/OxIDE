//! Regular expressions (D-531): tree-sitter-regex as a grammar named `regex`, for languages to
//! inject into their regex literals and patterns (JavaScript's `/…/`,
//! Python's `re`, Rust's `Regex::new`, Ruby's literals, Go's `regexp`). It
//! has no files of its own.

use std::sync::Arc;

use oxide_workbench::language::{GrammarContribution, Language, LanguageContributions};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");

pub struct Regex;

impl Language for Regex {
    fn id(&self) -> &'static str {
        "regex"
    }

    fn name(&self) -> &'static str {
        "Regular Expression"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            grammars: vec![GrammarContribution {
                names: vec!["regex", "regexp"],
                extensions: Vec::new(),
                make: Arc::new(grammar),
            }],
            ..Default::default()
        }
    }
}

pub fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new(
        "Regular Expression",
        tree_sitter_regex::LANGUAGE.into(),
        HIGHLIGHTS,
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn highlights() {
        let src = r"^(?<year>\d{4})-[a-z]+\b|x*$";
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        assert!(!doc.tree().unwrap().root_node().has_error());
        let all: Vec<(String, String)> = doc.highlight_lines(&rope, 0..1)[0]
            .iter()
            .map(|s| {
                (
                    src[s.bytes.clone()].to_string(),
                    doc.grammar().capture_names()[s.capture as usize].to_string(),
                )
            })
            .collect();
        // Neighbours of one colour come as one span (`^(?<`).
        let cap = |t: &str| {
            all.iter()
                .find(|(x, _)| x.contains(t))
                .map(|(_, c)| c.as_str())
        };
        assert_eq!(cap("^(?<"), Some("keyword"), "{all:?}");
        assert_eq!(cap("year"), Some("property"), "{all:?}");
        assert_eq!(cap(r"\d"), Some("string.escape"), "{all:?}");
        assert_eq!(cap("4"), Some("number"), "{all:?}");
        assert_eq!(cap("|"), Some("keyword"), "{all:?}");
    }
}
