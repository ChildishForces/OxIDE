//! TOML (ADR 0006, D-328): its tree-sitter grammar with curated
//! highlighting (keys as properties, table names as IntelliJ shows them),
//! tables folding and giving sticky headers, tables as symbols
//! (breadcrumbs, Structure), `#` comments. No tooling, so no profile.

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions,
};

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
            grammars: vec![GrammarContribution {
                names: vec!["toml"],
                extensions: vec!["toml"],
                make: grammar,
            }],
            comments: vec![CommentContribution {
                extensions: vec!["toml"],
                line: Some("#"),
                block: None,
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
