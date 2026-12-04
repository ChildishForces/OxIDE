//! HTML (D-401, PLAN.md §2.16 group 3): tree-sitter-html with a curated
//! query in IntelliJ's colours, `<script>` as JavaScript and `<style>` as
//! CSS (injections), elements folding, `<!-- -->` comments, IntelliJ's
//! icon, and the HTML language server (`vscode-html-language-server`
//! from `vscode-langservers-extracted`, else through npx): completion,
//! hover, formatting. Markdown code blocks marked `html` are coloured too.

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
    LanguageServer, repository_root, standard_semantic_capture,
};

mod editing;
pub mod emmet;

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const INJECTIONS: &str = include_str!("../queries/injections.scm");
const EXTENSIONS: &[&str] = &["html", "htm", "xhtml", "shtml"];

pub struct Html;

impl Language for Html {
    fn id(&self) -> &'static str {
        "html"
    }

    fn name(&self) -> &'static str {
        "HTML"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Emmet (S23).
            abbreviations: vec![emmet::contribution(EXTENSIONS.to_vec())],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                EXTENSIONS.to_vec(),
                &['"', '\''],
            )],
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "HTML File",
                extension: "html",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["html", "htm", "xhtml"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            language_servers: vec![LanguageServer {
                language_id: "html",
                extensions: EXTENSIONS.to_vec(),
                command: "vscode-html-language-server".into(),
                args: vec!["--stdio"],
                npx_package: Some("vscode-langservers-extracted"),
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                init_options: None,
                settings: serde_json::json!({ "html": { "format": { "enable": true }, "hover": { "documentation": true } } }),
                on_start: None,
                runtime_download: None,
                watch_files: false,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: repository_root,
                semantic_capture: standard_semantic_capture,
                consent: None,
                companion: None,
                settings_for: None,
                library_symbols: None,
                wanted: None,
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: None,
                block: Some(("<!--", "-->")),
                line_wrap: None,
            }],
            // Closing tags filled in, Wrap with Tag, Open in Browser (D-907).
            keys: vec![oxide_workbench::language::KeysContribution {
                extensions: EXTENSIONS.to_vec(),
                make: editing::keys,
            }],
            settings: editing::settings(),
            docs: vec![oxide_workbench::docs::page(
                "lang-html",
                include_str!("../docs/html.md"),
            )],
            commands: vec![editing::commands(EXTENSIONS.to_vec())],
            editor_toolbars: vec![oxide_workbench::language::EditorToolbarContribution {
                extensions: EXTENSIONS.to_vec(),
                items: |_, _| {
                    vec![oxide_workbench::language::ToolbarItem {
                        title: String::new(),
                        icon: Some(editing::browser_icon),
                        tip: "Open in Browser".into(),
                        click: oxide_workbench::language::ToolbarClick::Action(
                            editing::OPEN_IN_BROWSER,
                        ),
                    }]
                },
                watch: Vec::new(),
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: EXTENSIONS.to_vec(),
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/html.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("HTML", tree_sitter_html::LANGUAGE.into(), HIGHLIGHTS)?
        .with_folds(
            &["element", "script_element", "style_element", "comment"],
            &[],
        )
        .with_injections(INJECTIONS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Html.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}
