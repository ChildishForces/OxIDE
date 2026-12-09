//! Groovy (D-462): `.groovy`, `.gradle` (Gradle's Groovy build scripts,
//! with the Gradle icon), `.gvy`/`.gy`, and Jenkinsfiles, as IntelliJ IDEA
//! shows them.
//!
//! - **Grammar:** tree-sitter-groovy (Java's grammar with Groovy's
//!   closures, `def`, command calls such as `implementation '…'`, and
//!   strings).
//! - **Highlighting:** OxIDE's own query in IntelliJ's Darcula colours
//!   (`queries/`).
//! - **Structure:** classes, methods and fields; in a script, its top-level
//!   blocks (`plugins`, `dependencies`, a `tasks.register('test')` as
//!   `register`: a call is labelled by its name), not those nested in them.
//! - No server yet: Gradle scripts are the Gradle profile's to understand.

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, SymbolIcons,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["groovy", "gradle", "gvy", "gy"];

fn icon(svg: &'static [u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct Groovy;

impl Language for Groovy {
    /// Its projects build with Gradle (or Maven), which are Java's tooling
    /// (ADR 0021).
    fn requires(&self) -> &'static [&'static str] {
        &["java"]
    }

    fn id(&self) -> &'static str {
        "groovy"
    }

    fn name(&self) -> &'static str {
        "Groovy"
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
            grammars: vec![GrammarContribution {
                names: vec!["groovy", "gradle"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "groovy",
                names: vec!["Jenkinsfile", "Jenkinsfile.*"],
                interpreters: vec!["groovy"],
            }],
            file_icons: vec![
                FileIcon {
                    names: vec![],
                    extensions: vec!["gradle"],
                    icon: icon(include_bytes!("../icons/gradle.svg")),
                },
                FileIcon {
                    names: vec!["Jenkinsfile"],
                    extensions: vec!["groovy", "gvy", "gy"],
                    icon: icon(include_bytes!("../icons/groovy.svg")),
                },
            ],
            symbol_icons: vec![SymbolIcons {
                grammar: "Groovy",
                icon: symbol_icon,
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("//"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            ..Default::default()
        }
    }
}

fn symbol_icon(kind: &str, _parent: Option<&str>) -> Option<oxide_render::Icon> {
    use std::sync::OnceLock;
    macro_rules! cached {
        ($file:literal) => {{
            static ICON: OnceLock<oxide_render::Icon> = OnceLock::new();
            ICON.get_or_init(|| icon(include_bytes!(concat!("../icons/", $file))))
                .clone()
        }};
    }
    Some(match kind {
        "class_declaration" | "interface_declaration" | "enum_declaration" => {
            cached!("class.svg")
        }
        "method_declaration" | "function_definition" | "constructor_declaration" => {
            cached!("method.svg")
        }
        "variable_declarator" => cached!("field.svg"),
        "method_invocation" => cached!("method.svg"),
        _ => return None,
    })
}

/// Inside these, declarations and blocks are locals, not symbols.
const LOCAL_SCOPES: &[&str] = &["block", "closure", "constructor_body", "lambda_expression"];

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("Groovy", tree_sitter_groovy::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(&[
                "class_declaration",
                "interface_declaration",
                "enum_declaration",
                "method_declaration",
                "function_definition",
                "closure",
            ])
            .with_folds(
                &["map_literal", "array_literal"],
                &["line_comment", "block_comment", "import_declaration"],
            )
            .with_doc_block_comments(&[("/**", "*/")])
            .with_symbols(&[
                ("class_declaration", ""),
                ("interface_declaration", ""),
                ("enum_declaration", ""),
                ("method_declaration", "()"),
                ("function_definition", "()"),
                ("constructor_declaration", "()"),
                ("variable_declarator", ""),
                ("method_invocation", ""),
            ])
            .with_locals(&["variable_declarator", "method_invocation"], LOCAL_SCOPES),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    const GRADLE: &str = r#"plugins {
    id 'java'
}

def greeting = "hello"
version = '1.0'

dependencies {
    implementation 'com.google.guava:guava:33.0.0-jre'
}

tasks.register('hello') {
    doLast { println greeting }
}

/** Says it. */
class Greeter {
    String name;
    static final int MAX = 3
    String greet(int times) { return "hi " * times }
}
"#;

    fn doc(text: &str) -> (Rope, SyntaxDoc) {
        let rope = Rope::from_str(text);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        (rope, doc)
    }

    #[test]
    fn grammar_and_queries_load() {
        for g in Groovy.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// A script's top-level blocks and its classes are symbols (a call by
    /// its name); blocks nested in them aren't.
    #[test]
    fn structure() {
        let (rope, doc) = doc(GRADLE);
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(
            top,
            ["plugins", "greeting", "dependencies", "register", "Greeter"],
            "{top:?}"
        );
    }

    #[test]
    fn highlights() {
        let (rope, doc) = doc(GRADLE);
        let mut all = Vec::new();
        for (row, spans) in doc
            .highlight_lines(&rope, 0..rope.len_lines())
            .iter()
            .enumerate()
        {
            let line = rope.line(row).to_string();
            for s in spans {
                all.push((
                    line[s.bytes.clone()].to_string(),
                    doc.grammar().capture_names()[s.capture as usize].to_string(),
                ));
            }
        }
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("'java'"), Some("string"), "{all:?}");
        assert_eq!(cap("def"), Some("keyword"), "{all:?}");
        assert_eq!(cap("\"hello\""), Some("string"), "{all:?}");
        assert_eq!(
            cap("/** Says it. */"),
            Some("comment.documentation"),
            "{all:?}"
        );
        assert_eq!(cap("class"), Some("keyword"), "{all:?}");
        assert_eq!(cap("name"), Some("field"), "{all:?}");
        assert_eq!(cap("MAX"), Some("constant.static"), "{all:?}");
        assert_eq!(cap("greet"), Some("function"), "{all:?}");
        assert_eq!(cap("int"), Some("keyword"), "{all:?}");
        assert_eq!(cap("plugins"), None, "calls stay plain");
    }
}
