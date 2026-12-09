//! HTML (D-401): tree-sitter-html with a curated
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

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
mod editing;
pub mod emmet;
mod extract;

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
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // Emmet (S23).
            abbreviations: vec![emmet::contribution(EXTENSIONS.to_vec())],
            // External Documentation: MDN's page (S25).
            server_requests: vec![external_docs(EXTENSIONS.to_vec())],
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
            docs: vec![
                oxide_workbench::docs::page("lang-html", include_str!("../docs/html.md"))
                    .with_screenshots(crate::doc_shots::SCREENSHOTS),
            ],
            commands: vec![editing::commands(EXTENSIONS.to_vec())],
            // A file dropped in: its tag (S25).
            drops: vec![oxide_workbench::language::DropContribution {
                extensions: EXTENSIONS.to_vec(),
                insert: drop_tag,
            }],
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

/// A file dropped into a page (S25, IntelliJ's): `<link>` for a style
/// sheet, `<script>` for a script, `<img>`, `<video>` or `<audio>`, else a
/// link to it; its path relative to the page.
fn drop_tag(
    r: &oxide_workbench::language::DropRequest,
) -> Option<oxide_workbench::language::DropInsert> {
    if r.file.is_dir() {
        return None;
    }
    let href = oxide_workbench::language::relative_link(r.doc, r.file)
        .replace('"', "&quot;")
        .replace(' ', "%20");
    let ext = r
        .file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let name = r
        .file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let text = match ext.as_str() {
        "css" | "scss" | "less" => format!("<link rel=\"stylesheet\" href=\"{href}\">"),
        "js" | "mjs" | "cjs" | "ts" | "jsx" | "tsx" => {
            let module = if ext == "mjs" { " type=\"module\"" } else { "" };
            format!("<script{module} src=\"{href}\"></script>")
        }
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "bmp" | "ico" | "avif" => {
            format!("<img src=\"{href}\" alt=\"\">")
        }
        "mp4" | "webm" | "ogv" | "mov" => format!("<video src=\"{href}\" controls></video>"),
        "mp3" | "wav" | "ogg" | "oga" | "flac" | "m4a" => {
            format!("<audio src=\"{href}\" controls></audio>")
        }
        _ => format!("<a href=\"{href}\">{name}</a>"),
    };
    Some(oxide_workbench::language::DropInsert {
        text,
        copy_to: None,
    })
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("HTML", tree_sitter_html::LANGUAGE.into(), HIGHLIGHTS)?
        .with_folds(
            &["element", "script_element", "style_element", "comment"],
            &[],
        )
        .with_injections(INJECTIONS)
}

/// External Documentation (⇧F1, S25): the MDN page the server's hover
/// names (its `[MDN Reference](…)` link), opened.
pub fn mdn_reference(v: &serde_json::Value) -> oxide_workbench::language::ServerAnswer {
    use oxide_workbench::language::ServerAnswer;
    let contents = &v["contents"];
    let text = contents
        .as_str()
        .or_else(|| contents["value"].as_str())
        .map(str::to_string)
        .or_else(|| {
            contents.as_array().map(|a| {
                a.iter()
                    .filter_map(|c| c.as_str().or_else(|| c["value"].as_str()))
                    .collect::<Vec<_>>()
                    .join("\n")
            })
        })
        .unwrap_or_default();
    let url = text.match_indices("](").find_map(|(i, _)| {
        let rest = &text[i + 2..];
        let end = rest.find(')')?;
        let url = &rest[..end];
        url.starts_with("https://developer.mozilla.org/")
            .then(|| url.to_string())
    });
    match url {
        Some(u) => ServerAnswer::Open(u),
        None => ServerAnswer::Nothing("No external documentation for this".into()),
    }
}

/// The request.
fn external_docs(extensions: Vec<&'static str>) -> oxide_workbench::language::ServerRequest {
    oxide_workbench::language::ServerRequest {
        extensions,
        action: oxide_ui::kit::Action::new("editor.externalDocumentation"),
        title: "External Documentation",
        keys: Some("shift+f1"),
        method: "textDocument/hover",
        params: oxide_workbench::language::position_params,
        answer: mdn_reference,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mdn_reference_from_hover() {
        use oxide_workbench::language::ServerAnswer;
        let v = serde_json::json!({ "contents": { "kind": "markdown", "value": "Sets the colour.\n\n[MDN Reference](https://developer.mozilla.org/docs/Web/CSS/color)" } });
        assert_eq!(
            mdn_reference(&v),
            ServerAnswer::Open("https://developer.mozilla.org/docs/Web/CSS/color".into())
        );
        assert!(matches!(
            mdn_reference(&serde_json::json!({ "contents": "plain" })),
            ServerAnswer::Nothing(_)
        ));
    }

    #[test]
    fn dropped_files_become_tags() {
        use oxide_workbench::language::DropRequest;
        let doc = std::path::Path::new("/p/site/index.html");
        let tag = |f: &str| {
            drop_tag(&DropRequest {
                doc,
                root: std::path::Path::new("/p"),
                file: std::path::Path::new(f),
                text: "",
                at: 0,
            })
            .unwrap()
            .text
        };
        assert_eq!(
            tag("/p/site/css/main.css"),
            r#"<link rel="stylesheet" href="css/main.css">"#
        );
        assert_eq!(
            tag("/p/js/app.js"),
            r#"<script src="../js/app.js"></script>"#
        );
        assert_eq!(
            tag("/p/site/my logo.png"),
            r#"<img src="my%20logo.png" alt="">"#
        );
        assert_eq!(tag("/p/site/a.pdf"), r#"<a href="a.pdf">a.pdf</a>"#);
    }

    #[test]
    fn grammar_and_queries_load() {
        for g in Html.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}
