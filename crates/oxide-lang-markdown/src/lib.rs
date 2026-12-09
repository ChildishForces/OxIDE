//! The Markdown language (ADR 0006): block and inline grammars. Files
//! open as Markdown, and other languages inject it by name (rustdoc
//! comments, D-080). It has no tooling, so there is no Markdown profile.

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions, PreviewContribution,
};

mod commands;
/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
mod export;
mod fences;
mod format;
mod images;
mod keys;
pub mod links;
mod math;
mod outline;
mod pdf;
mod run;
pub mod server;
mod table;
/// Every table in a text (D-1092), as the editor lines them up.
pub use table::find as find_tables;
mod tooling;

/// Whether `path` is a Markdown document.
pub fn is_markdown(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The Settings page of Markdown's own settings, as IntelliJ's.
const PAGE: &str = "Languages & Frameworks/Markdown";

/// Keep the preview scrolled level with the editor (D-673).
const SYNC_SCROLL: &str = "markdown.preview.syncScroll";

fn settings() -> Vec<oxide_workbench::settings::SettingDef> {
    use oxide_workbench::settings::SettingDef;
    let mut v = vec![
        SettingDef::bool(
            SYNC_SCROLL,
            "Sync scroll in the editor and preview",
            PAGE,
            true,
        )
        .help(
            "The preview scrolls with the editor, keeping the text at the editor's top at its top.",
        ),
    ];
    v.extend(run::settings(PAGE));
    v.extend(format::settings());
    v.extend(keys::settings());
    v.extend(table::settings(PAGE));
    v.push(
        SettingDef::bool(
            commands::HIDE_TOOLBAR,
            "Markdown: hide floating toolbar",
            "Advanced Settings",
            false,
        )
        .help("The toolbar of styles that shows over text you select in a Markdown file."),
    );
    v
}

/// The folder a document's links are searched in (D-688): its
/// repository's, unless that's the home folder or above it (a `.git` in
/// the home folder, for dotfiles), when it's the document's own folder.
fn markdown_root(file: &std::path::Path) -> Option<std::path::PathBuf> {
    let root = oxide_workbench::language::repository_root(file)?;
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    if home.is_some_and(|h| h.starts_with(&root)) {
        return file.parent().map(std::path::Path::to_path_buf);
    }
    Some(root)
}

/// Markdown documents' extensions.
const EXTENSIONS: &[&str] = &["md", "markdown"];

const MARKDOWN_INJECTIONS: &str = include_str!("../queries/injections.scm");

pub struct Markdown;

impl Language for Markdown {
    fn id(&self) -> &'static str {
        "markdown"
    }

    fn name(&self) -> &'static str {
        "Markdown"
    }

    /// Pandoc, where it's installed (S25: Word export and import).
    fn profiles(&self) -> Vec<Box<dyn oxide_workbench::profile::LanguageProfile>> {
        vec![Box::new(tooling::pandoc::PandocProfile)]
    }

    fn contributions(&self) -> LanguageContributions {
        // Its server is OxIDE's own, run in process (D-671).
        oxide_lsp::register_in_process(server::COMMAND, server::serve);
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            language_servers: vec![oxide_workbench::language::LanguageServer {
                language_id: "markdown",
                extensions: EXTENSIONS.to_vec(),
                command: server::COMMAND.into(),
                args: Vec::new(),
                npx_package: None,
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: None,
                init_options: None,
                settings: serde_json::json!({}),
                on_start: None,
                runtime_download: None,
                // Told of files changed on disk: it keeps what it read
                // (D-688).
                watch_files: oxide_workbench::language::FileWatch::Project,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: markdown_root,
                semantic_capture: oxide_workbench::language::standard_semantic_capture,
                consent: None,
                companion: None,
                settings_for: None,
                icon: None,
                completion_detail: None,
                library_symbols: None,
                wanted: None,
            }],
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
            // Headings in Structure and breadcrumbs (D-670).
            symbol_icons: vec![oxide_workbench::language::SymbolIcons {
                grammar: "markdown",
                icon: outline::symbol_icon,
            }],
            comments: vec![CommentContribution {
                extensions: vec!["md"],
                line: None,
                block: Some(("<!--", "-->")),
                // ⌘/ as IntelliJ's (S19): `[//]: # (…)`, a link reference
                // no renderer shows.
                line_wrap: Some(("[//]: # (", ")")),
            }],
            // Editor and Preview (D-316): Markdown is the renderer's own
            // markup.
            previews: vec![PreviewContribution {
                extensions: vec!["md", "markdown"],
                to_markup: str::to_string,
                // Level with the editor (D-673); links to other
                // documents' headings (D-672).
                sync_scroll: Some(SYNC_SCROLL),
                anchor_line: Some(links::anchor_line),
                // The header's info line (D-1112).
                info: Some(info),
            }],
            settings: settings(),
            docs: vec![
                oxide_workbench::docs::page("markdown", include_str!("../docs/markdown.md"))
                    .with_screenshots(doc_shots::SCREENSHOTS),
            ],
            // The toolbar's styles and keys, the Insert popup, table
            // actions (D-675 to D-677).
            commands: vec![commands::contribution(EXTENSIONS.to_vec())],
            // TeX math in the preview (S25).
            diagrams: vec![oxide_workbench::language::DiagramContribution {
                names: math::NAMES.to_vec(),
                render: math::render,
                graph: None,
            }],
            // Code blocks, for Edit Code Fragment (S25).
            fragments: vec![oxide_workbench::language::FragmentContribution {
                extensions: EXTENSIONS.to_vec(),
                find: fences::find,
            }],
            // Files dropped in, and images' gutter icons (S25).
            drops: vec![oxide_workbench::language::DropContribution {
                extensions: EXTENSIONS.to_vec(),
                insert: images::drop_link,
            }],
            gutter_links: vec![oxide_workbench::language::GutterLinksContribution {
                extensions: EXTENSIONS.to_vec(),
                find: images::gutter,
            }],
            intention_catalogue: vec![oxide_workbench::language::IntentionInfo {
                id: "md-toc-omit".into(),
                title: "Omit heading from table of contents".into(),
                description: "Marks a heading so a generated table of contents leaves it out, or includes it again.".into(),
                ..Default::default()
            }],
            intentions: vec![oxide_workbench::language::IntentionContribution {
                extensions: EXTENSIONS.to_vec(),
                find: std::sync::Arc::new(commands::table_intentions),
                hide_kinds: Vec::new(),
                surround: Vec::new(),
                unwrap: None,
                find_at: None,
                hide_titles: Vec::new(),
            }],
            // Commands in shell code blocks, run with a ▶ (D-678).
            runnables: vec![oxide_workbench::language::RunnablesContribution {
                language: "markdown",
                extensions: EXTENSIONS.to_vec(),
                find: std::sync::Arc::new(run::runnables),
            }],
            config_types: vec![run::command_type()],
            // Reformat Code's style, for the server (D-679).
            server_config: vec![oxide_workbench::language::ServerConfig {
                language: "markdown",
                apply: format::configure,
            }],
            // Lists and tables as you type (D-674).
            keys: vec![oxide_workbench::language::KeysContribution {
                extensions: EXTENSIONS.to_vec(),
                make: keys::make,
            }],
            // Tables lined up in the view, with markers (D-1092).
            text_tables: vec![table::contribution(EXTENSIONS.to_vec())],
            // A table not lined up in its text (D-1092).
            inspections: vec![table::inspections(EXTENSIONS.to_vec())],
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
    .map(|g| {
        // Sections by their headings (D-670): symbols, folds, sticky
        // headers; and the blocks that fold as IntelliJ's do.
        g.with_symbols(&[("section", ""), ("setext_heading", "")])
            .with_labels(outline::section_label)
            .with_scopes(&["section"])
            .with_folds(
                &[
                    "fenced_code_block",
                    "block_quote",
                    "pipe_table",
                    "html_block",
                    "minus_metadata",
                    "plus_metadata",
                    "list",
                ],
                &[],
            )
    })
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

    type Outline = (Vec<(String, &'static str, usize)>, Vec<(usize, usize)>);

    fn outline(src: &str) -> Outline {
        use oxide_syntax::{Languages, SyntaxDoc};
        let rope = oxide_syntax::Rope::from_str(src);
        let doc = SyntaxDoc::new(
            std::sync::Arc::new(markdown_grammar().unwrap()),
            &Languages::none(),
            &rope,
        );
        let mut out = Vec::new();
        let mut stack = vec![(None, 0)];
        while let Some((parent, depth)) = stack.pop() {
            for s in doc.symbol_children(&rope, parent).into_iter().rev() {
                stack.push((Some(s.start), depth + 1));
                out.push((s.label, s.kind, depth, s.line));
            }
        }
        out.sort_by_key(|x| x.3);
        let symbols = out.into_iter().map(|(l, k, d, _)| (l, k, d)).collect();
        (symbols, doc.blocks_in(&rope, 0..rope.len_lines()))
    }

    #[test]
    fn headings_are_nested_symbols_and_sections_fold() {
        let src = "Intro text.\n\n# Title\n\nSome text.\n\n## Install\n\n```sh\ncargo build\ncargo test\n```\n\n## Usage\nRun it.\n\nSetext\n======\n\nEnd.\n";
        let (symbols, folds) = outline(src);
        assert_eq!(
            symbols,
            [
                ("Title".to_string(), "h1", 0),
                ("Install".to_string(), "h2", 1),
                ("Usage".to_string(), "h2", 1),
                ("Setext".to_string(), "h1", 2),
            ]
        );
        // Each section to its last line of text, not the next heading;
        // the code block on its own; nothing for the intro.
        assert_eq!(folds, [(2, 19), (6, 11), (8, 11), (13, 19)]);
    }

    #[test]
    fn both_grammars_load() {
        for g in Markdown.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}

/// The platform's spellchecker (D-725) over Markdown: prose checked, code
/// spans, code blocks and links' targets left out; and its cost on a
/// 5,000-line document (D-727's numbers).
#[cfg(test)]
mod spelling_tests {
    use std::path::Path;
    use std::sync::Arc;

    use oxide_workbench::spell::Spelling;

    #[test]
    fn prose_without_code_or_links() {
        let block = Arc::new(super::markdown_grammar().unwrap());
        let inline = Arc::new(super::markdown_inline_grammar().unwrap());
        let sp = Spelling::new();
        let b = block.clone();
        sp.set_grammars(
            Arc::new(move |p: &Path| (p.extension()? == "md").then(|| b.clone())),
            oxide_syntax::Languages::new(move |n| (n == "markdown_inline").then(|| inline.clone())),
        );
        let text = "# Notes\n\nThis servise keeps `todoz` in memry, see [the dokumentation](https://exmaple.com/dokz).\n\n```rust\nlet itmes = 1;\n```\n\nA final sentense.\n";
        let found: Vec<&str> = sp
            .typos(Path::new("a.md"), text)
            .into_iter()
            .map(|(r, _)| &text[r])
            .collect();
        assert_eq!(found, ["servise", "memry", "dokumentation", "sentense"]);
        let doc = "## A heading\n\nSome prose with a typo in it: recieve.\nAnother line of ordinary text here.\n\n".repeat(1000);
        oxide_workbench::spell::bundled();
        let t = std::time::Instant::now();
        let found = sp.typos(Path::new("big.md"), &doc);
        eprintln!(
            "{} lines of Markdown: {} typos in {:?}",
            doc.lines().count(),
            found.len(),
            t.elapsed()
        );
        assert_eq!(found.len(), 1000);
    }
}

/// The preview header's part of the info line (D-1112): "Markdown" and
/// the prose's words, outside fenced code blocks and front matter.
fn info(_: &std::path::Path, text: &str) -> String {
    let mut words = 0;
    let mut fence: Option<&str> = None;
    let mut lines = text.lines().peekable();
    // YAML front matter, at the very start.
    if lines.peek().is_some_and(|l| l.trim_end() == "---") {
        lines.next();
        for l in lines.by_ref() {
            if matches!(l.trim_end(), "---" | "...") {
                break;
            }
        }
    }
    for line in lines {
        let t = line.trim_start();
        if let Some(f) = fence {
            if t.starts_with(f) {
                fence = None;
            }
            continue;
        }
        if t.starts_with("```") {
            fence = Some("```");
            continue;
        }
        if t.starts_with("~~~") {
            fence = Some("~~~");
            continue;
        }
        words += t
            .split_whitespace()
            .filter(|w| w.chars().any(char::is_alphanumeric))
            .count();
    }
    format!(
        "Markdown \u{b7} {}",
        oxide_workbench::language::counted(words, "word", "words")
    )
}

#[cfg(test)]
mod info_tests {
    #[test]
    fn words_leave_out_code_and_front_matter() {
        let text = "---\ntitle: A B C\n---\n# Hello world\n\n```rust\nfn main() {}\n```\nOne, two - three.\n";
        assert_eq!(
            super::info(std::path::Path::new("a.md"), text),
            "Markdown \u{b7} 5 words"
        );
    }
}
