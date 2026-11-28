//! Kotlin (D-462): the language, as IntelliJ IDEA shows it.
//!
//! - **Grammar:** tree-sitter-kotlin-ng, for `.kt`, Kotlin scripts (`.kts`)
//!   and Gradle's Kotlin build scripts (`build.gradle.kts`,
//!   `settings.gradle.kts`, which get the Gradle script icon).
//! - **Highlighting:** OxIDE's own query in IntelliJ's Darcula colours for
//!   Kotlin (`queries/`).
//! - **Structure:** classes, objects, companions, functions and properties
//!   (not locals), with IntelliJ's Kotlin icons; KDoc rendered in place.
//! - **Runnables:** `main` and `@Test` functions (`runnables.rs`), run by
//!   the build tools' run configurations.
//! - **Language server** (`server.rs`, D-463): JetBrains' kotlin-lsp,
//!   downloaded on first use with the user's consent; rooted as Java's.

mod runnables;
pub mod server;

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
    LanguageServer, NewFileType, RunnablesContribution, SymbolIcons, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
const EXTENSIONS: &[&str] = &["kt", "kts"];

fn icon(svg: &'static [u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct Kotlin;

impl Language for Kotlin {
    fn id(&self) -> &'static str {
        "kotlin"
    }

    fn name(&self) -> &'static str {
        "Kotlin"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            grammars: vec![GrammarContribution {
                names: vec!["kotlin", "kt", "kts"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_icons: vec![
                FileIcon {
                    names: vec!["build.gradle.kts", "settings.gradle.kts"],
                    extensions: vec![],
                    icon: icon(include_bytes!("../icons/kotlinGradleScript.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["kt"],
                    icon: icon(include_bytes!("../icons/kotlin.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["kts"],
                    icon: icon(include_bytes!("../icons/kotlinScript.svg")),
                },
            ],
            symbol_icons: vec![SymbolIcons {
                grammar: "Kotlin",
                icon: symbol_icon,
            }],
            comments: vec![CommentContribution {
                extensions: EXTENSIONS.to_vec(),
                line: Some("//"),
                block: Some(("/*", "*/")),
            }],
            new_files: vec![NewFileType {
                title: "Kotlin File",
                extension: "kt",
            }],
            language_servers: vec![LanguageServer {
                language_id: "kotlin",
                extensions: EXTENSIONS.to_vec(),
                // Never found: `launch_for` starts it once downloaded.
                command: "kotlin-lsp".into(),
                args: Vec::new(),
                npx_package: None,
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: Some(server::launch),
                init_for: None,
                install_hint: None,
                on_start: None,
                runtime_download: None,
                watch_files: false,
                download: Some(server::download()),
                env: vec![("IJ_JAVA_OPTIONS", server::JAVA_OPTIONS)],
                init_options: None,
                settings: serde_json::Value::Null,
                reports_status: false,
                root_for: oxide_lang_java::java_root,
                semantic_capture: standard_semantic_capture,
                consent: None,
            }],
            // Run by Java's build tools' types (`jvm`).
            runnables: vec![RunnablesContribution {
                language: "jvm",
                extensions: vec!["kt"],
                find: Arc::new(runnables::find),
            }],
            ..Default::default()
        }
    }
}

/// IntelliJ's Kotlin node icons for a symbol (see icons/README.md).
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
        "class_declaration" => cached!("classKotlin.svg"),
        "object_declaration" | "companion_object" => cached!("objectKotlin.svg"),
        "function_declaration" => cached!("functionKotlin.svg"),
        "type_alias" => cached!("typeAlias.svg"),
        "variable_declaration" => cached!("property.svg"),
        _ => return None,
    })
}

/// Where a property is a local, not a member.
const LOCAL_SCOPES: &[&str] = &[
    "function_body",
    "lambda_literal",
    "anonymous_initializer",
    "getter",
    "setter",
    "for_statement",
];

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("Kotlin", tree_sitter_kotlin_ng::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(&[
                "class_declaration",
                "object_declaration",
                "companion_object",
                "function_declaration",
                "lambda_literal",
                "when_expression",
            ])
            .with_folds(
                &["value_arguments", "collection_literal"],
                &["line_comment", "block_comment", "import"],
            )
            .with_doc_block_comments(&[("/**", "*/")])
            .with_symbols(&[
                ("class_declaration", ""),
                ("object_declaration", ""),
                ("companion_object", ""),
                ("function_declaration", "()"),
                ("type_alias", ""),
                ("variable_declaration", ""),
            ])
            .with_locals(&["variable_declaration"], LOCAL_SCOPES),
    )
}

#[cfg(test)]
mod tests;
