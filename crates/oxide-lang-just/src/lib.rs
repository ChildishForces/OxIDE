//! justfiles (D-400): the `just` command runner's
//! recipes. tree-sitter-just, vendored (`grammar/`, built by `build.rs`),
//! with a curated query: recipes and their dependencies as functions,
//! variables as constants, settings and attributes; recipe bodies and
//! backticks as Bash. Recipes fold and are symbols; `#` comments. No
//! server, no profile.

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const INJECTIONS: &str = include_str!("../queries/injections.scm");
const EXTENSIONS: &[&str] = &["just"];

unsafe extern "C" {
    fn tree_sitter_just() -> *const ();
}

/// The vendored parser.
const LANGUAGE: tree_sitter_language::LanguageFn =
    // SAFETY: the generated parser's entry point, returning its static
    // `TSLanguage`, as every grammar crate wraps it.
    unsafe { tree_sitter_language::LanguageFn::from_raw(tree_sitter_just) };

pub struct Just;

impl Language for Just {
    fn id(&self) -> &'static str {
        "just"
    }

    fn name(&self) -> &'static str {
        "Just"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                EXTENSIONS.to_vec(),
                &['"', '\'', '`'],
            )],
            new_files: Vec::new(),
            grammars: vec![GrammarContribution {
                names: vec!["just", "justfile"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "just",
                names: vec!["justfile", "Justfile", ".justfile", "JUSTFILE"],
                interpreters: vec!["just"],
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: EXTENSIONS.to_vec(),
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/just.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("#"),
                block: None,
                line_wrap: None,
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("Just", LANGUAGE.into(), HIGHLIGHTS)?
        .with_scopes(&["recipe", "if_expression"])
        .with_folds(&[], &["comment"])
        .with_symbols(&[("recipe", "")])
        .with_injections(INJECTIONS)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Just.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// The vendored parser reads a justfile: recipes are symbols.
    #[test]
    fn recipes_are_symbols() {
        let text = "set dotenv-load\n\nversion := `git describe`\n\n# Build it\nbuild profile=\"release\": fmt\n    cargo build --profile {{profile}}\n\nfmt:\n    cargo fmt --all\n";
        let rope = Rope::from_str(text);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        assert!(
            !doc.tree().unwrap().root_node().has_error(),
            "parses cleanly"
        );
        let n = doc.symbol_children(&rope, None).len();
        assert_eq!(n, 2, "two recipes");
    }
}
