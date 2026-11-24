//! JSON (ADR 0006, D-328): its tree-sitter grammar with curated
//! highlighting (keys as properties), pairs folding and giving sticky
//! headers, keys as symbols (breadcrumbs, Structure). JSON with comments
//! (`.jsonc`) parses too. No tooling, so no profile.

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions,
};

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
            grammars: vec![GrammarContribution {
                names: vec!["json", "jsonc"],
                extensions: vec!["json", "jsonc"],
                make: grammar,
            }],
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
