//! Protocol Buffers (D-401): tree-sitter-proto
//! with its query (already specific-first), messages, enums and services
//! folding and as symbols, `//` and `/* */` comments, IntelliJ's icon, and
//! buf's language server (`buf lsp serve`, D-408; installed, else fetched
//! from npm's `@bufbuild/buf` with the user's package manager), rooted at
//! the nearest `buf.yaml`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
    LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["proto"];

pub struct Proto;

impl Language for Proto {
    fn id(&self) -> &'static str {
        "proto"
    }

    fn name(&self) -> &'static str {
        "Protocol Buffers"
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
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "Protocol Buffers File",
                extension: "proto",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["proto", "protobuf", "proto3"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            language_servers: vec![LanguageServer {
                language_id: "proto",
                extensions: EXTENSIONS.to_vec(),
                command: "buf".into(),
                args: vec!["lsp", "serve"],
                npx_package: Some("@bufbuild/buf"),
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
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: proto_root,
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
                line: Some("//"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: EXTENSIONS.to_vec(),
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/proto.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            ..Default::default()
        }
    }
}

/// A file's server root: the nearest folder above it with one of
/// `markers`, else the repository's.
fn root_by(file: &Path, markers: &[&str]) -> Option<PathBuf> {
    file.ancestors()
        .skip(1)
        .find(|d| markers.iter().any(|m| d.join(m).is_file()))
        .map(Path::to_path_buf)
        .or_else(|| repository_root(file))
}

fn proto_root(file: &Path) -> Option<PathBuf> {
    root_by(file, &["buf.yaml", "buf.work.yaml"])
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(oxide_syntax::Grammar::new(
        "Protocol Buffers",
        tree_sitter_proto::LANGUAGE.into(),
        HIGHLIGHTS,
    )?
    .with_scopes(&["message", "enum", "service", "oneof"])
    .with_folds(&[], &["comment", "import"])
    .with_symbols(&[
        ("message", ""),
        ("enum", ""),
        ("service", ""),
        ("rpc", "()"),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Proto.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}
