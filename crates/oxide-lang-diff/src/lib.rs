//! Patches and diffs (D-398): tree-sitter-diff
//! with a curated query (what's added in the theme's `diff.plus`, what's
//! taken out in `diff.minus`, hunk headers as labels), each file's
//! changes folding and as symbols, IntelliJ's icon. Code blocks in
//! Markdown marked `diff` or `patch` are coloured too.

use std::sync::Arc;

use oxide_workbench::language::{FileIcon, GrammarContribution, Language, LanguageContributions};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["diff", "patch"];

pub struct Diff;

impl Language for Diff {
    fn id(&self) -> &'static str {
        "diff"
    }

    fn name(&self) -> &'static str {
        "Patch"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // A patch's lines are typed as they are (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::none(
                EXTENSIONS.to_vec(),
            )],
            new_files: Vec::new(),
            grammars: vec![GrammarContribution {
                names: vec!["diff", "patch"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: EXTENSIONS.to_vec(),
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/patch.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("Patch", tree_sitter_diff::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(&["file_change", "hunk"])
            .with_symbols(&[("file_change", "")]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Diff.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}
