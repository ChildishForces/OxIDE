//! Java (D-462, ADR 0019): the language, as IntelliJ IDEA shows it.
//!
//! - **Grammar:** tree-sitter-java, for `.java`.
//! - **Highlighting:** a curated query in IntelliJ's Darcula colours for
//!   Java (`queries/`): keywords, method and constructor declarations,
//!   annotations, fields, constants and enum constants, type parameters,
//!   Javadoc (rendered in place). Class names and calls stay plain, as in
//!   IntelliJ.
//! - **Structure:** classes, interfaces, enums, records and annotation
//!   types, their methods, constructors and fields (not locals), with
//!   IntelliJ's icons; they fold and are sticky headers; imports fold.
//! - **Runnables:** `main` methods and JUnit/TestNG tests (`runnables.rs`);
//!   the build tools' run configurations run them (the Gradle and Maven
//!   profiles).
//! - **JDKs** (`jdks.rs`): the JDKs on this machine, and Settings ▸
//!   Languages & Frameworks ▸ Java ▸ JDK, per project: Automatic (the
//!   version the project asks for, else the newest) or one found.
//! - Its language server (IntelliJ's own analysis, headless; ADR 0019)
//!   comes in the next milestone.

pub mod jdks;
mod runnables;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
    NewFileType, RunnablesContribution, SymbolIcons,
};
use oxide_workbench::settings::{SettingDef, Settings};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["java"];

/// The JDK setting: `auto` or a JDK's home.
pub const JDK: &str = "java.jdk";
const PAGE: &str = "Languages & Frameworks/Java";

/// The JDK a project uses, from the settings (its home), if one's found.
pub fn jdk(settings: &Settings, root: Option<&Path>) -> Option<PathBuf> {
    let all = jdks::scan(&jdks::Places::system());
    jdks::resolve(&all, &settings.text(JDK), root).map(|j| j.home.clone())
}

fn jdk_choices(_: Option<&Path>) -> Vec<(String, String)> {
    jdks::choices(&jdks::scan(&jdks::Places::system()))
}

fn icon(svg: &'static [u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct Java;

impl Language for Java {
    fn id(&self) -> &'static str {
        "java"
    }

    fn name(&self) -> &'static str {
        "Java"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            grammars: vec![GrammarContribution {
                names: vec!["java"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: EXTENSIONS.to_vec(),
                icon: icon(include_bytes!("../icons/java.svg")),
            }],
            symbol_icons: vec![SymbolIcons {
                grammar: "Java",
                icon: symbol_icon,
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("//"),
                block: Some(("/*", "*/")),
            }],
            new_files: vec![NewFileType {
                title: "Java File",
                extension: "java",
            }],
            runnables: vec![RunnablesContribution {
                language: "java",
                extensions: EXTENSIONS.to_vec(),
                find: Arc::new(runnables::find),
            }],
            settings: vec![
                SettingDef::choice_with(JDK, "JDK", PAGE, jdk_choices, "auto")
                    .help("Builds, runs and the language server use it. Automatic picks the version the project asks for (.java-version, .sdkmanrc or .tool-versions), else the newest JDK found.")
                    .per_project()
                    .section("JDK"),
            ],
            ..Default::default()
        }
    }
}

/// IntelliJ's node icons for a symbol (see icons/README.md).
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
        "class_declaration" => cached!("class.svg"),
        "interface_declaration" => cached!("interface.svg"),
        "enum_declaration" => cached!("enum.svg"),
        "record_declaration" => cached!("record.svg"),
        "annotation_type_declaration" => cached!("annotation.svg"),
        "method_declaration" | "constructor_declaration" | "compact_constructor_declaration" => {
            cached!("method.svg")
        }
        "variable_declarator" | "enum_constant" => cached!("field.svg"),
        _ => return None,
    })
}

/// Where a variable is a local, not a field.
const LOCAL_SCOPES: &[&str] = &[
    "block",
    "constructor_body",
    "lambda_expression",
    "for_statement",
    "enhanced_for_statement",
    "try_with_resources_statement",
    "catch_clause",
];

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("Java", tree_sitter_java::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(&[
                "class_declaration",
                "interface_declaration",
                "enum_declaration",
                "record_declaration",
                "annotation_type_declaration",
                "method_declaration",
                "constructor_declaration",
                "compact_constructor_declaration",
                "lambda_expression",
            ])
            .with_folds(
                &["switch_block", "array_initializer", "static_initializer"],
                &["line_comment", "block_comment", "import_declaration"],
            )
            .with_doc_block_comments(&[("/**", "*/")])
            .with_symbols(&[
                ("class_declaration", ""),
                ("interface_declaration", ""),
                ("enum_declaration", ""),
                ("record_declaration", ""),
                ("annotation_type_declaration", ""),
                ("method_declaration", "()"),
                ("constructor_declaration", "()"),
                ("compact_constructor_declaration", "()"),
                ("enum_constant", ""),
                ("variable_declarator", ""),
            ])
            .with_locals(&["variable_declarator"], LOCAL_SCOPES),
    )
}

#[cfg(test)]
mod tests;
