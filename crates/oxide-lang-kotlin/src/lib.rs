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
/// The shapes OxIDE's own intentions work on (D-512).
const INTENTIONS: &str = include_str!("../queries/intentions.scm");
/// What implements and overrides what (D-495).
const HIERARCHY: &str = include_str!("../queries/hierarchy.scm");
const EXTENSIONS: &[&str] = &["kt", "kts"];

fn icon(svg: &'static [u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct Kotlin;

impl Language for Kotlin {
    /// Its projects build with Gradle (or Maven), which are Java's tooling
    /// (ADR 0021).
    fn requires(&self) -> &'static [&'static str] {
        &["java"]
    }

    fn id(&self) -> &'static str {
        "kotlin"
    }

    fn name(&self) -> &'static str {
        "Kotlin"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // How statements end, for Complete Current Statement (D-587).
            statements: vec![oxide_workbench::language::StatementsContribution {
                extensions: EXTENSIONS.to_vec(),
                end: None,
                blocks: vec![
                    "if",
                    "else",
                    "while",
                    "for",
                    "when",
                    "try",
                    "fun",
                    "class",
                    "interface",
                    "object",
                ],
            }],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                EXTENSIONS.to_vec(),
                &['"', '\''],
            )],
            // OxIDE's own ⌥Enter intentions, Surround With, Unwrap (D-512).
            intentions: intentions(),
            intention_catalogue: intention_catalogue(),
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
                line_wrap: None,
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
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: Some(server::download()),
                env: vec![("IJ_JAVA_OPTIONS", server::JAVA_OPTIONS)],
                init_options: None,
                settings: serde_json::Value::Null,
                reports_status: false,
                root_for: oxide_lang_java::java_root,
                semantic_capture: standard_semantic_capture,
                consent: None,
                companion: None,
                settings_for: None,
                icon: None,
                completion_detail: None,
                library_symbols: None,
                wanted: None,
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

/// How the language writes what the intentions engine writes (D-512).
pub const INTENTION_SYNTAX: oxide_workbench::language::IntentionSyntax =
    oxide_workbench::language::IntentionSyntax {
        not: "!",
        and: &["&&"],
        or: &["||"],
        write_and: "&&",
        write_or: "||",
        negated: &[("<", ">="), (">", "<="), ("==", "!="), ("===", "!==")],
        flipped: &[
            ("<", ">"),
            ("<=", ">="),
            ("==", "=="),
            ("!=", "!="),
            ("===", "==="),
            ("!==", "!=="),
        ],
        true_: "true",
        false_: "false",
        if_else: "if ($c) {\n$i$u$t\n$i} else {\n$i$u$e\n$i}",
        return_stmt: "return $x",
        assign_stmt: "$v = $x",
        ternary: None,
    };

/// Surround With's templates (⌥⌘T, D-512).
const SURROUND: &[oxide_workbench::language::SurroundTemplate] = {
    use oxide_workbench::language::SurroundTemplate as T;
    &[
        T {
            title: "if",
            head: "if ($0) {",
            tail: "}",
        },
        T {
            title: "if / else",
            head: "if ($0) {",
            tail: "} else {\n}",
        },
        T {
            title: "while",
            head: "while ($0) {",
            tail: "}",
        },
        T {
            title: "do / while",
            head: "do {",
            tail: "} while ($0)",
        },
        T {
            title: "for",
            head: "for ($0 in ) {",
            tail: "}",
        },
        T {
            title: "try / catch",
            head: "try {",
            tail: "} catch ($0e: Exception) {\n}",
        },
        T {
            title: "try / finally",
            head: "try {",
            tail: "} finally {\n$0}",
        },
        T {
            title: "run { }",
            head: "run {$0",
            tail: "}",
        },
    ]
};

/// The language's own intentions (D-512).
fn intentions() -> Vec<oxide_workbench::language::IntentionContribution> {
    let lang: oxide_syntax::tree_sitter::Language = tree_sitter_kotlin_ng::LANGUAGE.into();
    vec![oxide_workbench::language::IntentionContribution {
        extensions: EXTENSIONS.to_vec(),
        find: oxide_workbench::intentions_query::finder(lang.clone(), INTENTIONS, INTENTION_SYNTAX)
            .expect("bundled intentions query compiles"),
        hide_kinds: Vec::new(),
        surround: SURROUND.to_vec(),
        unwrap: Some(
            oxide_workbench::intentions_query::unwrapper(lang, INTENTIONS)
                .expect("bundled intentions query compiles"),
        ),
        find_at: None,
        hide_titles: vec![
            // A dialog's other button offered as an action (D-504).
            " → Cancel",
        ],
    }]
}

#[cfg(test)]
mod intention_tests {
    use oxide_workbench::intentions_query::apply;

    fn found(src: &str, unwrap: bool) -> Vec<(&'static str, String, String)> {
        let i = src.find('|').unwrap();
        let text = src.replacen('|', "", 1);
        let all = super::intentions();
        let f = &all[0];
        let list = if unwrap {
            (f.unwrap.as_ref().unwrap())(&text, i..i)
        } else {
            (f.find)(&text, i..i)
        };
        list.into_iter()
            .map(|x| (x.id, x.title, apply(&text, &x.edits)))
            .collect()
    }

    fn one(id: &str, src: &str) -> String {
        let f = found(src, false);
        f.iter()
            .find(|x| x.0 == id)
            .unwrap_or_else(|| panic!("no {id} in {f:?}"))
            .2
            .clone()
    }

    fn ids(src: &str) -> Vec<&'static str> {
        found(src, false).into_iter().map(|x| x.0).collect()
    }

    #[test]
    fn kotlin_intentions() {
        let src = "fun f(): Int {\n    i|f (a < b && !c) {\n        go()\n    } else {\n        stop()\n    }\n}\n";
        assert_eq!(
            one("invert-if", src),
            "fun f(): Int {\n    if (a >= b || c) {\n        stop()\n    } else {\n        go()\n    }\n}\n"
        );
        assert_eq!(one("flip-binary", "val y = a <| b"), "val y = b > a");
        assert_eq!(one("de-morgan", "val y = a |&& b"), "val y = !(!a || !b)");
        assert!(!ids("val y = f() <| g()").contains(&"flip-binary"));
        assert!(
            one("invert-if", "i|f (true) {\n    a()\n} else {\n    b()\n}\n")
                .starts_with("if (false)")
        );
        let u = found("fun f() {\n    while (x) {\n        g|()\n    }\n}\n", true);
        assert_eq!(u[0].2, "fun f() {\n    g()\n}\n");
        assert_eq!(super::intentions()[0].hide_titles, vec![" → Cancel"]);
    }
}

/// Its own intentions as Settings ▸ Editor ▸ Intentions lists them (S23):
/// the engine's its query allows, then its own (id, title, description).
fn intention_catalogue() -> Vec<oxide_workbench::language::IntentionInfo> {
    let mut all = oxide_workbench::intentions_query::catalogue(INTENTIONS);
    all.extend(OWN_INTENTIONS.iter().map(|(id, title, description)| {
        oxide_workbench::language::IntentionInfo {
            id: (*id).into(),
            title: (*title).into(),
            description: (*description).into(),
            ..Default::default()
        }
    }));
    all
}

/// Its own intentions (S23): id, title, what it does.
const OWN_INTENTIONS: &[(&str, &str, &str)] = &[];
