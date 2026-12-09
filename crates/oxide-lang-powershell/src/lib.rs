//! PowerShell (D-530): tree-sitter-powershell with
//! its query, functions folding and as symbols, `#` and `<# #>` comments,
//! our own icon, and scripts by their `#!` line (`pwsh`). No language
//! server yet: PowerShell Editor Services needs `pwsh` and a copy of its
//! bundle, started by its own script (see D-530).

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["ps1", "psm1", "psd1"];
/// Files that are PowerShell by name.
const NAMES: &[&str] = &[];

fn icon() -> oxide_render::Icon {
    oxide_render::Icon::from_svg(include_bytes!("../icons/powershell.svg"))
        .expect("bundled icon is valid SVG")
}

pub struct PowerShell;

impl Language for PowerShell {
    fn id(&self) -> &'static str {
        "powershell"
    }

    fn name(&self) -> &'static str {
        "PowerShell"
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
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "PowerShell Script",
                extension: "ps1",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["powershell", "pwsh", "ps1"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "ps1",
                names: NAMES.to_vec(),
                interpreters: vec!["pwsh", "powershell"],
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("#"),
                block: Some(("<#", "#>")),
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
    Ok(oxide_syntax::Grammar::new(
        "PowerShell",
        tree_sitter_powershell::LANGUAGE.into(),
        HIGHLIGHTS,
    )?
    .with_scopes(&["function_statement"])
    .with_folds(
        &[
            "function_statement",
            "script_block_expression",
            "statement_block",
            "hash_literal_expression",
        ],
        &["comment"],
    )
    .with_symbols(&[("function_statement", "()")]))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in PowerShell.contributions().grammars {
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
    fn highlights_and_symbols() {
        let src = "# Greets.\nfunction Get-Greeting {\n    param([string]$Name)\n    if ($Name -eq \"\") { return \"Hi\" }\n    Write-Output \"Hello $Name\"\n}\n";
        let all = spans(src);
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("# Greets."), Some("comment"), "{all:?}");
        assert_eq!(cap("function"), Some("keyword"), "{all:?}");
        assert_eq!(cap("Write-Output"), Some("function"), "{all:?}");
        assert_eq!(cap("-eq"), Some("operator"), "{all:?}");
        let s = symbols(src);
        assert_eq!(s.len(), 1, "{s:?}");
    }
}
