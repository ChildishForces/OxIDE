//! Shell scripts: Bash, sh and zsh (D-388). tree-sitter-bash with curated
//! highlighting in IntelliJ's Shell Script colours, folding of functions,
//! conditionals, loops and `case`, functions as symbols (breadcrumbs,
//! Structure), `#` comments.
//!
//! Its language server is bash-language-server (`npm i -g
//! bash-language-server`, else run through npx): completion, hover,
//! go to definition, and ShellCheck's diagnostics when `shellcheck` is
//! installed. zsh files use the Bash grammar, which reads most of them.

use oxide_workbench::language::{
    CommentContribution, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, repository_root, standard_semantic_capture,
};
use serde_json::json;

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["sh", "bash", "zsh", "ksh", "command", "bats"];

/// Shell files known by name (D-396), as IntelliJ's Shell Script file
/// type: the shells' startup files, and build scripts that are shell.
const BASH_FILES: &[&str] = &[
    ".bashrc",
    ".bash_profile",
    ".bash_login",
    ".bash_logout",
    ".bash_aliases",
    ".profile",
    "bashrc",
    "bash_profile",
    "profile",
    ".envrc",
    ".xprofile",
    "PKGBUILD",
    "APKBUILD",
];
const ZSH_FILES: &[&str] = &[
    ".zshrc",
    ".zshenv",
    ".zprofile",
    ".zlogin",
    ".zlogout",
    "zshrc",
    "zshenv",
    "zprofile",
];

pub struct Bash;

impl Language for Bash {
    fn id(&self) -> &'static str {
        "shellscript"
    }

    fn name(&self) -> &'static str {
        "Shell Script"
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
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "Shell Script",
                extension: "sh",
            }],
            grammars: vec![GrammarContribution {
                // Code blocks' info strings too (```sh, ```console).
                names: vec!["bash", "sh", "shell", "shellscript", "zsh", "console"],
                extensions: EXTENSIONS.to_vec(),
                make: std::sync::Arc::new(grammar),
            }],
            language_servers: vec![LanguageServer {
                language_id: "shellscript",
                extensions: EXTENSIONS.to_vec(),
                command: "bash-language-server".into(),
                args: vec!["start"],
                npx_package: Some("bash-language-server"),
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                init_options: None,
                settings: json!({ "bashIde": {} }),
                on_start: None,
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: repository_root,
                semantic_capture: standard_semantic_capture,
                consent: None,
                companion: None,
                settings_for: None,
                icon: None,
                completion_detail: None,
                library_symbols: None,
                wanted: None,
            }],
            // By name, and scripts without an extension by their `#!`.
            file_types: vec![
                FileTypeContribution {
                    extension: "bash",
                    names: BASH_FILES.to_vec(),
                    interpreters: vec!["bash", "sh", "dash", "ash", "ksh", "mksh"],
                },
                FileTypeContribution {
                    extension: "zsh",
                    names: ZSH_FILES.to_vec(),
                    interpreters: vec!["zsh"],
                },
            ],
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
    Ok(oxide_syntax::Grammar::new(
        "Shell Script",
        tree_sitter_bash::LANGUAGE.into(),
        HIGHLIGHTS,
    )?
    .with_scopes(&[
        "function_definition",
        "if_statement",
        "for_statement",
        "c_style_for_statement",
        "while_statement",
        "case_statement",
    ])
    .with_folds(&["heredoc_body"], &["comment"])
    .with_symbols(&[("function_definition", "()")]))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Bash.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// Functions are symbols, both ways of writing them.
    #[test]
    fn functions_are_symbols() {
        let text = "#!/bin/bash\nbuild() {\n  cargo build\n}\nfunction clean {\n  rm -rf out\n}\n";
        let rope = Rope::from_str(text);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::default(), &rope);
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(top.len(), 2, "{top:?}");
        assert!(
            top[0].starts_with("build") && top[1].contains("clean"),
            "{top:?}"
        );
    }

    /// (text, capture) for each span on `row`.
    fn spans_of(src: &str, row: usize) -> Vec<(String, String)> {
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        let line = rope.line(row).to_string();
        doc.highlight_lines(&rope, row..row + 1)[0]
            .iter()
            .map(|s| {
                (
                    line[s.bytes.clone()].to_string(),
                    doc.grammar().capture_names()[s.capture as usize].to_string(),
                )
            })
            .collect()
    }

    fn capture<'a>(spans: &'a [(String, String)], text: &str) -> Option<&'a str> {
        spans
            .iter()
            .find(|(t, _)| t == text)
            .map(|(_, c)| c.as_str())
    }

    /// What the curated query colours (OxIDE's first-match rule).
    #[test]
    fn highlights() {
        let src =
            "#!/bin/sh\nbuild() {\n  local p=$1\n  echo \"x $p ${HOME}\" $(date)\n  exit 1\n}\n";
        let spans = |row| spans_of(src, row);
        assert_eq!(
            capture(&spans(0), "#!/bin/sh"),
            Some("comment"),
            "#!/bin/sh"
        );
        assert_eq!(capture(&spans(1), "build"), Some("function"), "build");
        assert_eq!(capture(&spans(2), "local"), Some("keyword"), "local");
        assert_eq!(capture(&spans(2), "p"), Some("property"), "p");
        assert_eq!(capture(&spans(2), "$1"), Some("property"), "$1");
        assert_eq!(capture(&spans(3), "$p"), Some("property"), "$p");
        assert_eq!(capture(&spans(4), "exit"), Some("keyword"), "exit");
        assert_eq!(capture(&spans(3), "echo"), None, "echo");
        assert_eq!(capture(&spans(3), "$("), Some("punctuation.special"), "$(");
    }
}
