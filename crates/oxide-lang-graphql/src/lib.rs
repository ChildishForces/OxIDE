//! GraphQL (D-401): tree-sitter-graphql with
//! OxIDE's own query (the crate ships none), types and operations folding
//! and as symbols, `#` comments, IntelliJ's icon, and GraphQL's language
//! server (`graphql-lsp server -m stream`, D-408; installed, else fetched
//! from npm's `graphql-language-service-cli`), rooted at the nearest
//! GraphQL config (`.graphqlrc`, `graphql.config.*`), which tells it the
//! schema: without one it checks syntax only.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
    LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["graphql", "gql", "graphqls"];

pub struct GraphQl;

impl Language for GraphQl {
    fn id(&self) -> &'static str {
        "graphql"
    }

    fn name(&self) -> &'static str {
        "GraphQL"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "GraphQL File",
                extension: "graphql",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["graphql", "gql"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            language_servers: vec![LanguageServer {
                language_id: "graphql",
                extensions: EXTENSIONS.to_vec(),
                command: "graphql-lsp".into(),
                args: vec!["server", "-m", "stream"],
                npx_package: Some("graphql-language-service-cli"),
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
                root_for: graphql_root,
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
                names: vec![],
                extensions: EXTENSIONS.to_vec(),
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/graphql.svg"))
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

fn graphql_root(file: &Path) -> Option<PathBuf> {
    root_by(
        file,
        &[
            ".graphqlrc",
            ".graphqlrc.yml",
            ".graphqlrc.yaml",
            ".graphqlrc.json",
            "graphql.config.js",
            "graphql.config.ts",
            "graphql.config.yml",
            "graphql.config.json",
        ],
    )
}

const DEFINITIONS: &[&str] = &[
    "object_type_definition",
    "interface_type_definition",
    "enum_type_definition",
    "input_object_type_definition",
    "union_type_definition",
    "operation_definition",
    "fragment_definition",
];

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    let symbols: Vec<(&'static str, &'static str)> = DEFINITIONS.iter().map(|d| (*d, "")).collect();
    Ok(
        oxide_syntax::Grammar::new("GraphQL", tree_sitter_graphql::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(DEFINITIONS)
            .with_folds(&[], &["comment"])
            .with_symbols(&symbols),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in GraphQl.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}
