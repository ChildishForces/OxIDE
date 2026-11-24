//! CSS and SCSS (ADR 0006, D-328): their tree-sitter grammars with curated
//! highlighting (`queries/`), folding and sticky headers on rules and
//! at-rule blocks (and SCSS's mixins, functions and control blocks), rules,
//! mixins and functions as symbols (breadcrumbs, Structure), and their
//! comments. No tooling, so no profile.

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions,
};

const CSS_HIGHLIGHTS: &str = include_str!("../queries/css-highlights.scm");
const SCSS_HIGHLIGHTS: &str = include_str!("../queries/scss-highlights.scm");

/// Blocks that fold and give sticky headers.
const CSS_SCOPES: &[&str] = &[
    "rule_set",
    "media_statement",
    "supports_statement",
    "keyframes_statement",
    "keyframe_block",
];
const SCSS_SCOPES: &[&str] = &[
    "rule_set",
    "media_statement",
    "supports_statement",
    "keyframes_statement",
    "keyframe_block",
    "mixin_statement",
    "function_statement",
    "include_statement",
    "each_statement",
    "for_statement",
    "while_statement",
    "if_statement",
];
/// Symbols: a rule is its selectors (its text up to `{`).
const CSS_SYMBOLS: &[(&str, &str)] = &[
    ("rule_set", ""),
    ("media_statement", ""),
    ("supports_statement", ""),
    ("keyframes_statement", ""),
];
const SCSS_SYMBOLS: &[(&str, &str)] = &[
    ("rule_set", ""),
    ("media_statement", ""),
    ("supports_statement", ""),
    ("keyframes_statement", ""),
    ("mixin_statement", "()"),
    ("function_statement", "()"),
];

pub struct Css;

impl Language for Css {
    fn id(&self) -> &'static str {
        "css"
    }

    fn name(&self) -> &'static str {
        "CSS"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            grammars: vec![
                GrammarContribution {
                    names: vec!["css"],
                    extensions: vec!["css"],
                    make: css_grammar,
                },
                GrammarContribution {
                    names: vec!["scss", "sass"],
                    extensions: vec!["scss"],
                    make: scss_grammar,
                },
            ],
            comments: vec![
                CommentContribution {
                    extensions: vec!["css"],
                    line: None,
                    block: Some(("/*", "*/")),
                },
                CommentContribution {
                    extensions: vec!["scss"],
                    line: Some("//"),
                    block: Some(("/*", "*/")),
                },
            ],
            ..Default::default()
        }
    }
}

fn css_grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("CSS", tree_sitter_css::LANGUAGE.into(), CSS_HIGHLIGHTS)?
            .with_scopes(CSS_SCOPES)
            .with_folds(&["comment"], &[])
            .with_symbols(CSS_SYMBOLS),
    )
}

fn scss_grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("SCSS", tree_sitter_scss::language(), SCSS_HIGHLIGHTS)?
            .with_scopes(SCSS_SCOPES)
            .with_folds(&["comment"], &["js_comment"])
            .with_symbols(SCSS_SYMBOLS),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammars_and_queries_load() {
        for g in Css.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}

#[cfg(test)]
mod symbol_tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    /// Rules are their (first line's) selectors; SCSS mixins their names.
    #[test]
    fn rules_and_mixins_are_symbols() {
        let text = ".a > li:hover,\n#main a {\n  color: red;\n}\n@media (x) {\n  .b { c: d; }\n}\n";
        let rope = Rope::from_str(text);
        let doc = SyntaxDoc::new(
            Arc::new(super::css_grammar().unwrap()),
            &Languages::default(),
            &rope,
        );
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(top, [".a > li:hover", "@media (x)"]);
        let text = "@mixin card($r: 4px) {\n  a: b;\n}\n";
        let rope = Rope::from_str(text);
        let doc = SyntaxDoc::new(
            Arc::new(super::scss_grammar().unwrap()),
            &Languages::default(),
            &rope,
        );
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(top, ["card()"]);
    }
}
