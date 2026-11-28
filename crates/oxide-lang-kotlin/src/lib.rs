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
/// What implements and overrides what (D-495).
const HIERARCHY: &str = include_str!("../queries/hierarchy.scm");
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
            // The gutter's implements / implemented markers (D-495).
            hierarchy: vec![hierarchy()],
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

/// Kotlin's hierarchy finder (D-495): up by the supertypes' definitions
/// and a member by name, down by implementations (the defaults).
fn hierarchy() -> oxide_workbench::language::HierarchyContribution {
    oxide_workbench::language::HierarchyContribution::from_query(
        EXTENSIONS.to_vec(),
        tree_sitter_kotlin_ng::LANGUAGE.into(),
        HIERARCHY,
    )
    .expect("the bundled hierarchy query compiles")
}

#[cfg(test)]
mod hierarchy_tests {
    use oxide_workbench::language::HierarchyKind::{self, *};

    fn found(src: &str) -> Vec<(usize, String, HierarchyKind, Vec<String>)> {
        (super::hierarchy().find)(src)
            .into_iter()
            .map(|i| {
                (
                    i.line,
                    i.name,
                    i.kind,
                    i.supers.into_iter().map(|s| s.name).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn abstract_or_open_overrides_go_both_ways() {
        let src = "abstract class B : S {\n    abstract override fun area(): Double\n    open override fun name() = \"\"\n}\n";
        let kinds: Vec<(usize, HierarchyKind)> = (super::hierarchy().find)(src)
            .into_iter()
            .map(|i| (i.line, i.kind))
            .collect();
        let certain = Implementing {
            what: "method",
            certain: true,
        };
        assert_eq!(
            kinds,
            vec![
                (0, Type),
                (1, certain),
                (
                    1,
                    Member {
                        provided: false,
                        what: "method"
                    }
                ),
                (2, certain),
                (
                    2,
                    Member {
                        provided: true,
                        what: "method"
                    }
                ),
            ]
        );
    }

    #[test]
    fn interfaces_classes_objects_and_overrides() {
        let src = "\
interface Named : Base {
    fun name(): String
    val label: String
    fun d() = 1
}

abstract class Base(x: Int) : Shape, a.Named, Comparable<Base> {
    abstract fun area(): Double
    open fun describe() = \"\"
    override fun name() = \"b\"
    fun plain() {}
    open val p: Int = 1
}

class Square : Base(1) {
    override fun area() = 1.0
}

object O : Named {
    override fun name() = \"o\"
}
";
        let s = |x: &str| x.to_string();
        let base = vec![s("Shape"), s("Named"), s("Comparable")];
        let certain = Implementing {
            what: "method",
            certain: true,
        };
        assert_eq!(
            found(src),
            vec![
                (0, s("Named"), Interface, vec![s("Base")]),
                (
                    1,
                    s("name"),
                    Member {
                        provided: false,
                        what: "method"
                    },
                    vec![s("Base")]
                ),
                (
                    2,
                    s("label"),
                    Member {
                        provided: false,
                        what: "property"
                    },
                    vec![s("Base")]
                ),
                (
                    3,
                    s("d"),
                    Member {
                        provided: true,
                        what: "method"
                    },
                    vec![s("Base")]
                ),
                (6, s("Base"), Type, base.clone()),
                (
                    7,
                    s("area"),
                    Implementing {
                        what: "method",
                        certain: false
                    },
                    base.clone()
                ),
                (
                    7,
                    s("area"),
                    Member {
                        provided: false,
                        what: "method"
                    },
                    base.clone()
                ),
                (
                    8,
                    s("describe"),
                    Implementing {
                        what: "method",
                        certain: false
                    },
                    base.clone()
                ),
                (
                    8,
                    s("describe"),
                    Member {
                        provided: true,
                        what: "method"
                    },
                    base.clone()
                ),
                (9, s("name"), certain, base.clone()),
                (
                    11,
                    s("p"),
                    Implementing {
                        what: "property",
                        certain: false
                    },
                    base.clone()
                ),
                (
                    11,
                    s("p"),
                    Member {
                        provided: true,
                        what: "property"
                    },
                    base.clone()
                ),
                (14, s("Square"), Type, vec![s("Base")]),
                (15, s("area"), certain, vec![s("Base")]),
                (19, s("name"), certain, vec![s("Named")]),
            ]
        );
    }
}
