//! Makefiles (D-398): tree-sitter-make with a
//! curated query (targets as functions, as IntelliJ shows them), recipes
//! as Bash, rules and conditionals folding, rules as symbols, `#`
//! comments, IntelliJ's icon. No server.

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const INJECTIONS: &str = include_str!("../queries/injections.scm");
const EXTENSIONS: &[&str] = &["mk", "make", "makefile"];

pub struct Make;

impl Language for Make {
    fn id(&self) -> &'static str {
        "makefile"
    }

    fn name(&self) -> &'static str {
        "Makefile"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                EXTENSIONS.to_vec(),
                &['"', '\''],
            )],
            new_files: Vec::new(),
            grammars: vec![GrammarContribution {
                names: vec!["make", "makefile"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "makefile",
                names: vec!["Makefile", "makefile", "GNUmakefile", "Makefile.*"],
                interpreters: vec!["make"],
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("#"),
                block: None,
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: EXTENSIONS.to_vec(),
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/makefile.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("Makefile", tree_sitter_make::LANGUAGE.into(), HIGHLIGHTS)?
        .with_scopes(&["rule", "conditional", "define_directive"])
        .with_folds(&[], &["comment"])
        .with_symbols(&[("rule", "")])
        .with_injections(INJECTIONS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Make.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}
