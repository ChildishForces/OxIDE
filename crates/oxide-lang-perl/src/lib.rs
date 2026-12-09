//! Perl (D-531): tree-sitter-perl's own grammar
//! (published as ts-parser-perl) with a curated query, packages and
//! subroutines as symbols and sticky headers, `#` comments, POD as doc
//! comments, our own icon, `cpanfile` and scripts by their `#!` line, and
//! Perl Navigator as the language server (from PATH, else through npx).

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["pl", "pm", "t", "psgi", "pod", "PL"];
/// Files that are Perl by name.
const NAMES: &[&str] = &["cpanfile", "Makefile.PL", "Build.PL"];

fn icon() -> oxide_render::Icon {
    oxide_render::Icon::from_svg(include_bytes!("../icons/perl.svg"))
        .expect("bundled icon is valid SVG")
}

pub struct Perl;

impl Language for Perl {
    fn id(&self) -> &'static str {
        "perl"
    }

    fn name(&self) -> &'static str {
        "Perl"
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
                title: "Perl Script",
                extension: "pl",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["perl", "pl"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "pl",
                names: NAMES.to_vec(),
                interpreters: vec!["perl", "perl5"],
            }],
            language_servers: vec![LanguageServer {
                language_id: "perl",
                extensions: EXTENSIONS.to_vec(),
                command: "perlnavigator".into(),
                args: vec!["--stdio"],
                // Perl Navigator (MIT) from npm when it isn't installed.
                npx_package: Some("perlnavigator-server"),
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                init_options: None,
                settings: serde_json::json!({ "perlnavigator": {} }),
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
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("#"),
                block: None,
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
    Ok(
        oxide_syntax::Grammar::new("Perl", ts_parser_perl::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(&["subroutine_declaration_statement", "package_statement"])
            .with_folds(
                &[
                    "subroutine_declaration_statement",
                    "method_declaration_statement",
                    "conditional_statement",
                    "loop_statement",
                    "for_statement",
                    "cstyle_for_statement",
                    "block_statement",
                    "anonymous_subroutine_expression",
                    "anonymous_array_expression",
                    "anonymous_hash_expression",
                    "heredoc_content",
                ],
                &["comment", "pod"],
            )
            .with_symbols(&[
                ("package_statement", ""),
                ("subroutine_declaration_statement", "()"),
                ("method_declaration_statement", "()"),
            ]),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Perl.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    fn spans(src: &str) -> Vec<(String, String)> {
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        assert!(!doc.tree().unwrap().root_node().has_error(), "parses");
        let rows = rope.len_lines();
        doc.highlight_lines(&rope, 0..rows)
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

    #[test]
    fn highlights_and_symbols() {
        let src = "#!/usr/bin/perl\nuse strict;\npackage Shop::Cart;\n\n# Adds one.\nsub add {\n    my ($self, $item) = @_;\n    push @{ $self->{items} }, $item;\n    print \"Added $item\\n\";\n    return $self->count();\n}\n\n1;\n";
        let all = spans(src);
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("# Adds one."), Some("comment"), "{all:?}");
        assert_eq!(cap("use"), Some("keyword"), "{all:?}");
        assert_eq!(cap("strict"), Some("type"), "{all:?}");
        assert_eq!(cap("Shop::Cart"), Some("type"), "{all:?}");
        assert_eq!(cap("add"), Some("function"), "{all:?}");
        assert_eq!(cap("my"), Some("keyword"), "{all:?}");
        assert_eq!(cap("push"), Some("function.builtin"), "{all:?}");
        assert_eq!(cap("count"), Some("function.method"), "{all:?}");
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(top.len(), 2, "{top:?}");
    }
}
