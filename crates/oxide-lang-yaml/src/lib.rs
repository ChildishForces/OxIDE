//! YAML (ADR 0006, D-328): its tree-sitter grammar with curated
//! highlighting (keys as properties), mapping pairs and list items folding
//! and giving sticky headers, keys as symbols (breadcrumbs, Structure),
//! `#` comments. No tooling, so no profile.

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");

pub struct Yaml;

impl Language for Yaml {
    fn id(&self) -> &'static str {
        "yaml"
    }

    fn name(&self) -> &'static str {
        "YAML"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            grammars: vec![GrammarContribution {
                names: vec!["yaml", "yml"],
                extensions: vec!["yaml", "yml"],
                make: grammar,
            }],
            comments: vec![CommentContribution {
                extensions: vec!["yaml", "yml"],
                line: Some("#"),
                block: None,
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("YAML", tree_sitter_yaml::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(&["block_mapping_pair", "block_sequence_item"])
            .with_folds(&[], &["comment"])
            .with_symbols(&[("block_mapping_pair", "")]),
    )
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
