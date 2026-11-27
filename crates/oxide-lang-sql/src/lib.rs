//! SQL (D-401, PLAN.md §2.16 group 3): tree-sitter-sequel (a broad SQL
//! grammar: PostgreSQL, MySQL, SQLite and others' common forms) with its
//! query adapted to OxIDE's, statements folding, `--` and `/* */`
//! comments, IntelliJ's icon. No server yet; a database module (PLAN.md
//! §2.14) would bring the schema it needs.

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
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
            grammars: vec![GrammarContribution {
                names: vec!["sql", "postgresql", "postgres", "mysql", "sqlite"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("--"),
                block: Some(("/*", "*/")),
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
