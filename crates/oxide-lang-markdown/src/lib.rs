//! The Markdown language (ADR 0006): block and inline grammars. Files
//! open as Markdown, and other languages inject it by name (rustdoc
//! comments, D-080). It has no tooling, so there is no Markdown profile.

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions, PreviewContribution,
};

const MARKDOWN_INJECTIONS: &str = include_str!("../queries/injections.scm");

pub struct Markdown;

impl Language for Markdown {
    fn id(&self) -> &'static str {
        "markdown"
    }

    fn name(&self) -> &'static str {
        "Markdown"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Prose (D-583): brackets and code spans' backticks, no `"`.
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                vec!["md"],
                &['`'],
            )],
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "Markdown File",
                extension: "md",
            }],
            grammars: vec![
                GrammarContribution {
                    names: vec!["markdown", "md"],
                    extensions: vec!["md"],
                    make: std::sync::Arc::new(markdown_grammar),
                },
                GrammarContribution {
                    names: vec!["markdown_inline"],
                    extensions: vec![],
                    make: std::sync::Arc::new(markdown_inline_grammar),
                },
            ],
            comments: vec![CommentContribution {
                extensions: vec!["md"],
                line: None,
                block: Some(("<!--", "-->")),
            }],
            // Editor and Preview (D-316): Markdown is the renderer's own
            // markup.
            previews: vec![PreviewContribution {
                extensions: vec!["md", "markdown"],
                to_markup: str::to_string,
            }],
            ..Default::default()
        }
    }
}

fn markdown_grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new(
        "markdown",
        tree_sitter_md::LANGUAGE.into(),
        tree_sitter_md::HIGHLIGHT_QUERY_BLOCK,
    )?
    .with_injections(MARKDOWN_INJECTIONS)
}

fn markdown_inline_grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new(
        "markdown_inline",
        tree_sitter_md::INLINE_LANGUAGE.into(),
        tree_sitter_md::HIGHLIGHT_QUERY_INLINE,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_grammars_load() {
        for g in Markdown.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}
