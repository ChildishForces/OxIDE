//! WIT (D-388): the WebAssembly component model's interface language, as
//! OxIDE's plugin interface (`wit/`, ADR 0018) is written. The Bytecode
//! Alliance's tree-sitter-wit with curated highlighting (feature gates as
//! attributes), folding of interfaces, worlds and types,
//! declarations as symbols, `//` and `/* */` comments and `///` docs.
//! No language server.

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");

pub struct Wit;

impl Language for Wit {
    fn id(&self) -> &'static str {
        "wit"
    }

    fn name(&self) -> &'static str {
        "WIT"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            new_files: Vec::new(),
            grammars: vec![GrammarContribution {
                names: vec!["wit"],
                extensions: vec!["wit"],
                make: std::sync::Arc::new(grammar),
            }],
            comments: vec![CommentContribution {
                extensions: vec!["wit"],
                line: Some("//"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            ..Default::default()
        }
    }
}

const ITEMS: &[&str] = &[
    "interface_item",
    "world_item",
    "record_item",
    "variant_items",
    "enum_items",
    "flags_items",
    "resource_item",
];

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    let mut symbols: Vec<(&'static str, &'static str)> = ITEMS.iter().map(|k| (*k, "")).collect();
    symbols.extend([
        ("func_item", ""),
        ("resource_method", ""),
        ("type_item", ""),
    ]);
    Ok(
        oxide_syntax::Grammar::new("WIT", tree_sitter_wit::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(ITEMS)
            .with_folds(&["block_comment"], &["line_comment"])
            .with_doc_comments(&["///"])
            .with_symbols(&symbols),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Wit.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// OxIDE's own plugin interface parses without errors, and its
    /// interfaces and worlds are symbols.
    #[test]
    fn the_plugin_interface_parses() {
        let text = std::fs::read_to_string("../../wit/oxide-plugin.wit").unwrap();
        let rope = Rope::from_str(&text);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::default(), &rope);
        assert!(
            !doc.tree().unwrap().root_node().has_error(),
            "parses cleanly"
        );
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(
            top,
            [
                "types",
                "host",
                "plugin",
                "inspector",
                "actions",
                "annotator"
            ]
        );
    }

    /// (text, capture) for each span on `row`.
    fn spans_of(src: &str, row: usize) -> Vec<(String, String)> {
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        let line = rope.line(row).to_string();
        doc.highlight_lines(&rope, row..row + 1)[0]
            .iter()
            .map(|s| {
                (
                    line[s.bytes.clone()].to_string(),
                    doc.grammar().capture_names()[s.capture as usize].to_string(),
                )
            })
            .collect()
    }

    fn capture<'a>(spans: &'a [(String, String)], text: &str) -> Option<&'a str> {
        spans
            .iter()
            .find(|(t, _)| t == text)
            .map(|(_, c)| c.as_str())
    }

    /// What the curated query colours (OxIDE's first-match rule).
    #[test]
    fn highlights() {
        let src = "package a:b@1.0.0;\ninterface types {\n    /// Docs.\n    record problem { start: u32, kind: severity }\n    @since(version = 1.0.0)\n    f: func(p: problem) -> list<u8>;\n}\n";
        let spans = |row| spans_of(src, row);
        assert_eq!(capture(&spans(1), "types"), Some("type"), "types");
        assert_eq!(capture(&spans(3), "problem"), Some("type"), "problem");
        assert_eq!(capture(&spans(3), "start"), Some("property"), "start");
        assert_eq!(capture(&spans(3), "u32"), Some("type.builtin"), "u32");
        assert_eq!(capture(&spans(3), "severity"), Some("type"), "severity");
        assert_eq!(capture(&spans(3), "record"), Some("keyword"), "record");
        assert_eq!(
            capture(&spans(2), "/// Docs."),
            Some("comment.documentation"),
            "/// Docs."
        );
        assert_eq!(capture(&spans(5), "f"), Some("function"), "f");
        assert_eq!(capture(&spans(0), "1.0.0"), Some("number"), "1.0.0");
        assert_eq!(capture(&spans(4), "@since"), Some("attribute"), "a gate");
    }
}
