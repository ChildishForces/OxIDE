//! SQL (D-401): tree-sitter-sequel (a broad SQL
//! grammar: PostgreSQL, MySQL, SQLite and others' common forms) with its
//! query adapted to OxIDE's, statements folding, `--` and `/* */`
//! comments, IntelliJ's icon, and sql-language-server (`sql-language-server
//! up --method stdio`, D-408; installed, else fetched from npm): keyword
//! completion and linting. A connection (`.sqllsrc.json`) gives it a
//! schema; the database tools (ROADMAP.md, P5a) would bring OxIDE's own.

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
    LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["sql", "psql", "pgsql", "mysql", "ddl", "dml"];

pub struct Sql;

impl Language for Sql {
    fn id(&self) -> &'static str {
        "sql"
    }

    fn name(&self) -> &'static str {
        "SQL"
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
                title: "SQL File",
                extension: "sql",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["sql", "postgresql", "postgres", "mysql", "sqlite"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            language_servers: vec![LanguageServer {
                language_id: "sql",
                extensions: EXTENSIONS.to_vec(),
                command: "sql-language-server".into(),
                args: vec!["up", "--method", "stdio"],
                npx_package: Some("sql-language-server"),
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
                line: Some("--"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: EXTENSIONS.to_vec(),
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/sql.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("SQL", tree_sitter_sequel::LANGUAGE.into(), HIGHLIGHTS)?
            .with_folds(&["statement"], &["comment"]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Sql.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}
