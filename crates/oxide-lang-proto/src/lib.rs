//! Protocol Buffers (D-401, PLAN.md §2.16 group 3): tree-sitter-proto
//! with its query (already specific-first), messages, enums and services
//! folding and as symbols, `//` and `/* */` comments, IntelliJ's icon. No
//! server yet (buf's and protols need installing; a later addition).

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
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
            grammars: vec![GrammarContribution {
                names: vec!["proto", "protobuf", "proto3"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("//"),
                block: Some(("/*", "*/")),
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
