//! CSS and SCSS (ADR 0006, D-328): their tree-sitter grammars with curated
//! highlighting (`queries/`), folding and sticky headers on rules and
//! at-rule blocks (and SCSS's mixins, functions and control blocks), rules,
//! mixins and functions as symbols (breadcrumbs, Structure), and their
//! comments. No tooling, so no profile.
//!
//! Their language server (D-330): VS Code's `vscode-css-language-server`
//! (npm `vscode-langservers-extracted`, run with `npx` when it isn't
//! installed), one for both, telling them apart by `languageId`: syntax
//! errors and lint warnings (unknown properties, empty rules, duplicate
//! properties…), completion and hover of properties and values with their
//! browser support, colours, and formatting. Settings ▸ Languages &
//! Frameworks ▸ Style Sheets turns validation off.

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod emmet;
mod indented;
mod refactor;

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions, LanguageServer,
    ServerConfig, repository_root, standard_semantic_capture,
};
use oxide_workbench::settings::{SettingDef, Settings};
use serde_json::{Value, json};

const PAGE: &str = "Languages & Frameworks/Style Sheets";

/// A bundled icon for files with `extension` (our own SVGs: parsing can't
/// fail at run time).
fn file_icon(extension: &'static str, svg: &[u8]) -> oxide_workbench::language::FileIcon {
    oxide_workbench::language::FileIcon {
        names: Vec::new(),
        extensions: vec![extension],
        icon: oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG"),
    }
}

/// Each dialect's section (the server asks for `css`, `scss`, `less`).
fn dialect(validate: bool) -> Value {
    json!({
        "validate": validate,
        "completion": { "triggerPropertyValueCompletion": true, "completePropertyWithSemicolon": true },
        "hover": { "documentation": true, "references": true },
    })
}

fn configure(s: &Settings, server: &mut LanguageServer) {
    let on = s.bool("css.validate");
    oxide_workbench::language::merge(
        &mut server.settings,
        &json!({ "css": { "validate": on }, "scss": { "validate": on }, "less": { "validate": on } }),
    );
}

const CSS_HIGHLIGHTS: &str = include_str!("../queries/css-highlights.scm");
const SCSS_HIGHLIGHTS: &str = include_str!("../queries/scss-highlights.scm");
const LESS_HIGHLIGHTS: &str = include_str!("../queries/less-highlights.scm");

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
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // Emmet (S23).
            abbreviations: vec![emmet::contribution(vec!["css", "scss", "less"])],
            // External Documentation: MDN's page (S25).
            server_requests: vec![external_docs(vec!["css", "scss", "less"])],
            // What types in pairs (D-583).
            pairs: vec![
                oxide_workbench::language::PairsContribution::quotes(vec!["css", "scss", "less"], &['"', '\'']),
            ],
            // New ▸ in the project view (D-426).
            new_files: vec![
                oxide_workbench::language::NewFileType {
                    title: "Stylesheet",
                    extension: "css",
                },
                oxide_workbench::language::NewFileType {
                    title: "Sass File",
                    extension: "sass",
                },
                oxide_workbench::language::NewFileType {
                    title: "Stylus File",
                    extension: "styl",
                },
            ],
            grammars: vec![
                GrammarContribution {
                    names: vec!["css"],
                    extensions: vec!["css"],
                    make: std::sync::Arc::new(css_grammar),
                },
                GrammarContribution {
                    names: vec!["scss", "sass"],
                    extensions: vec!["scss"],
                    make: std::sync::Arc::new(scss_grammar),
                },
                // LESS (D-402): its own patterns, then CSS's.
                GrammarContribution {
                    names: vec!["less"],
                    extensions: vec!["less"],
                    make: std::sync::Arc::new(less_grammar),
                },
            ],
            language_servers: vec![LanguageServer {
                language_id: "css",
                extensions: vec!["css", "scss", "less"],
                document_languages: vec![("scss", "scss"), ("less", "less")],
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                command: "vscode-css-language-server".into(),
                args: vec!["--stdio"],
                npx_package: Some("vscode-langservers-extracted"),
                init_options: Some(json!({ "provideFormatter": true })),
                settings: json!({ "css": dialect(true), "scss": dialect(true), "less": dialect(true) }),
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
            },
            // Sass's indented syntax (S25): Some Sass's server (npm, MIT),
            // which reads it; through npx when it isn't installed.
            LanguageServer {
                language_id: "sass",
                extensions: vec!["sass"],
                document_languages: vec![("sass", "sass")],
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                command: "some-sass-language-server".into(),
                args: vec!["--stdio"],
                npx_package: Some("some-sass-language-server"),
                init_options: None,
                settings: json!({}),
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
            settings: vec![
                SettingDef::bool("css.validate", "Validate style sheets", PAGE, true)
                    .help("Syntax errors, and warnings for unknown properties, empty rules, duplicate properties and more, in CSS and SCSS."),
            ],
            server_config: vec![ServerConfig {
                language: "css",
                apply: configure,
            }],
            comments: vec![
                CommentContribution {
                    extensions: vec!["css"],
                    line: None,
                    block: Some(("/*", "*/")),
                    line_wrap: None,
                },
                CommentContribution {
                    extensions: vec!["scss", "less", "sass", "styl", "stylus"],
                    line: Some("//"),
                    block: Some(("/*", "*/")),
                    line_wrap: None,
                },
            ],
            // Introduce and Inline Variable (S25).
            intentions: vec![oxide_workbench::language::IntentionContribution {
                extensions: vec!["css", "scss", "less"],
                find: std::sync::Arc::new(|_, _| Vec::new()),
                hide_kinds: Vec::new(),
                surround: Vec::new(),
                unwrap: None,
                find_at: Some(std::sync::Arc::new(refactor::find)),
                hide_titles: Vec::new(),
            }],
            intention_catalogue: refactor::catalogue(),
            docs: vec![oxide_workbench::docs::page("lang-css", include_str!("../docs/css.md")).with_screenshots(crate::doc_shots::SCREENSHOTS)],
            // Move Ruleset to File… (S25), in Refactor.
            commands: vec![refactor::commands::contribution()],
            // Sass's indented syntax and Stylus (S25): highlighted a line
            // at a time, as there's no grammar for either.
            highlighters: vec![
                (vec!["sass"], || indented::highlighter(false)),
                (vec!["styl", "stylus"], || indented::highlighter(true)),
            ],
            // OpenIDEA's SCSS, Sass and LESS icons (D-1128); CSS keeps
            // the platform's.
            file_icons: vec![
                file_icon("scss", include_bytes!("../icons/scss.svg")),
                file_icon("sass", include_bytes!("../icons/sass.svg")),
                file_icon("less", include_bytes!("../icons/less.svg")),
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

fn less_grammar() -> Result<oxide_syntax::Grammar, String> {
    let query = format!("{LESS_HIGHLIGHTS}\n{CSS_HIGHLIGHTS}");
    Ok(
        oxide_syntax::Grammar::new("LESS", tree_sitter_less::language(), &query)?
            .with_scopes(CSS_SCOPES)
            .with_folds(&["comment"], &["js_comment"])
            .with_symbols(CSS_SYMBOLS),
    )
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
    fn one_server_tells_css_from_scss() {
        let s = &Css.contributions().language_servers[0];
        assert_eq!(s.language_for(std::path::Path::new("a/b.css")), "css");
        assert_eq!(s.language_for(std::path::Path::new("a/b.scss")), "scss");
    }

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
