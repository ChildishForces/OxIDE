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
//! - **Language server** (`server.rs`, D-463): IntelliJ Community's own
//!   analysis, headless, behind OxIDE's plugin; its platform downloaded on
//!   first use with the user's consent. Rooted at the nearest Gradle
//!   settings, else the outermost `pom.xml`, else the repository.
//! - **Debugging** (D-466): IntelliJ's own debugger, served by the same
//!   process (its `oxide-dap.port`); the run types start the program
//!   waiting for it (`run.rs`).

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod tooling;

pub mod jdks;
pub mod run;
mod runnables;
pub mod server;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, DebugAdapter, DebugTransport, ExceptionFilter, FileIcon,
    GrammarContribution, Language, LanguageContributions, LanguageServer, NewFileType,
    RunnablesContribution, ServerConfig, SymbolIcons, repository_root, standard_semantic_capture,
};
use oxide_workbench::settings::{SettingDef, Settings};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
/// What implements and overrides what (D-500).
const HIERARCHY: &str = include_str!("../queries/hierarchy.scm");
/// The shapes OxIDE's own intentions work on (D-514).
const INTENTIONS: &str = include_str!("../queries/intentions.scm");
const EXTENSIONS: &[&str] = &["java"];

/// The JDK setting: `auto` or a JDK's home.
pub const JDK: &str = "java.jdk";
const PAGE: &str = "Languages & Frameworks/Java";

/// The JDK a project uses, from the settings (its home), if one's found.
pub fn jdk(settings: &Settings, root: Option<&Path>) -> Option<PathBuf> {
    let all = jdks::scan(&jdks::Places::system());
    jdks::resolve(&all, &settings.text(JDK), root).map(|j| j.home.clone())
}

/// A Java file's project: the nearest Gradle settings' folder, else the
/// outermost of the folders above it with a `pom.xml` (a Maven
/// aggregator's), else the nearest Gradle build's, else the repository's.
pub fn java_root(file: &Path) -> Option<PathBuf> {
    let ancestors = || file.ancestors().skip(1);
    let has = |d: &Path, names: &[&str]| names.iter().any(|n| d.join(n).is_file());
    if let Some(d) = ancestors().find(|d| has(d, &["settings.gradle.kts", "settings.gradle"])) {
        return Some(d.to_path_buf());
    }
    let mut pom = None;
    for d in ancestors() {
        if has(d, &["pom.xml"]) {
            pom = Some(d.to_path_buf());
        } else if pom.is_some() {
            break;
        }
    }
    pom.or_else(|| {
        ancestors()
            .find(|d| has(d, &["build.gradle.kts", "build.gradle"]))
            .map(Path::to_path_buf)
    })
    .or_else(|| repository_root(file))
}

fn jdk_choices(_: Option<&Path>) -> Vec<(String, String)> {
    jdks::choices(&jdks::scan(&jdks::Places::system()))
}

fn icon(svg: &'static [u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct Java;

impl Language for Java {
    fn profiles(&self) -> Vec<Box<dyn oxide_workbench::profile::LanguageProfile>> {
        vec![
            Box::new(tooling::gradle::GradleProfile),
            Box::new(tooling::maven::MavenProfile),
        ]
    }

    fn id(&self) -> &'static str {
        "java"
    }

    fn name(&self) -> &'static str {
        "Java"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // How statements end, for Complete Current Statement (D-587).
            statements: vec![oxide_workbench::language::StatementsContribution {
                extensions: EXTENSIONS.to_vec(),
                end: Some(';'),
                blocks: vec!["if", "else", "while", "for", "do", "switch", "try", "class", "interface", "enum", "record"],
            }],
            // What types in pairs (D-583).
            pairs: vec![
                oxide_workbench::language::PairsContribution::quotes(EXTENSIONS.to_vec(), &['"', '\'']),
            ],
            // The gutter's implements / implemented markers (D-500).
            hierarchy: vec![hierarchy()],
            // OxIDE's own ⌥Enter intentions, Surround With, Unwrap (D-514);
            // the server's are IntelliJ's.
            intentions: vec![intentions()],
            intention_catalogue: intention_catalogue(),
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
                line_wrap: None,
            }],
            new_files: vec![NewFileType {
                title: "Java File",
                extension: "java",
            }],
            // Java's and Kotlin's runnables share the build tools' types.
            runnables: vec![RunnablesContribution {
                language: "jvm",
                extensions: EXTENSIONS.to_vec(),
                find: Arc::new(runnables::find),
            }],
            // IntelliJ's debugger, in the language server's process (D-466):
            // a plan's `debugServer` says where; nothing is started here.
            debug_adapters: vec![DebugAdapter {
                force_step_into: None,
                jump: None,
                continue_threads: None,
                tune: None,
                language: "jvm",
                extensions: vec!["java", "kt", "kts"],
                adapter_id: "intellij",
                command: |_| "oxide-intellij-lsp".into(),
                args: Vec::new(),
                transport: DebugTransport::Stdio,
                // IntelliJ's "Any exception" breakpoint, uncaught and caught.
                exception_filters: vec![
                    ExceptionFilter { id: "uncaught", label: "Java: uncaught exceptions", default: false, function: None, setting: None },
                    ExceptionFilter { id: "caught", label: "Java: caught exceptions", default: false, function: None, setting: None },
                ],
                launch: |_| serde_json::json!({}),
                console: None,
                attach: None,
            }],
            config_types: vec![
                run::config_type(Some(icon(include_bytes!("../icons/gradle.svg")))),
                run::maven_type(Some(icon(include_bytes!("../icons/maven.svg")))),
                run::application_type(Some(icon(include_bytes!("../icons/application.svg")))),
            ],
            language_servers: vec![LanguageServer {
                language_id: "java",
                extensions: EXTENSIONS.to_vec(),
                // Never found: `launch_for` starts it, once the platform's
                // downloaded and a JDK 25+ is there.
                command: "oxide-intellij-lsp".into(),
                args: Vec::new(),
                npx_package: None,
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: Some(server::launch),
                init_for: None,
                install_hint: Some(
                    "it runs on a JDK 25 or newer: install one (with Homebrew: brew install openjdk), then reopen the file",
                ),
                on_start: None,
                // Without a JDK 25+, JetBrains Runtime (D-477).
                runtime_download: Some(server::runtime_download),
                // Headless, IntelliJ runs no file watcher (D-478).
                watch_files: oxide_workbench::language::FileWatch::Project,
                download: Some(server::platform()),
                env: Vec::new(),
                init_options: None,
                settings: serde_json::Value::Null,
                reports_status: false,
                root_for: java_root,
                semantic_capture: standard_semantic_capture,
                consent: None,
                companion: None,
                settings_for: None,
                icon: None,
                completion_detail: None,
                library_symbols: None,
                wanted: None,
            }],
            server_config: vec![ServerConfig {
                language: "java",
                apply: server::configure,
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

/// Java's hierarchy finder (D-500): up by the server's declaration (our
/// IntelliJ server's super methods, exact), down by its implementation
/// search.
fn hierarchy() -> oxide_workbench::language::HierarchyContribution {
    oxide_workbench::language::HierarchyContribution::from_query(
        EXTENSIONS.to_vec(),
        tree_sitter_java::LANGUAGE.into(),
        HIERARCHY,
    )
    .expect("the bundled hierarchy query compiles")
    .up(oxide_workbench::language::UpStrategy::Declaration)
}

#[cfg(test)]
mod hierarchy_tests {
    use oxide_workbench::language::HierarchyKind::{self, *};

    #[test]
    fn interfaces_classes_records_and_enums() {
        let src = "\
interface Shape extends Named, java.io.Serializable {
  double area();
  default String name() { return \"\"; }
}
abstract class Base<T> extends Parent<T> implements Shape, Comparable<Base<T>> {
  public abstract double area();
  @Override public String name() { return \"b\"; }
  @java.lang.Override public String toString() { return \"\"; }
  void plain() {}
}
record R(int x) implements Shape { public double area() { return 1; } }
enum E implements Shape { A; public double area() { return 0; } }
";
        let found: Vec<(usize, String, HierarchyKind, Vec<String>)> =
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
                .collect();
        let s = |x: &str| x.to_string();
        let shape = vec![s("Named"), s("Serializable")];
        let base = vec![s("Parent"), s("Shape"), s("Comparable")];
        let candidate = Implementing {
            what: "method",
            certain: false,
        };
        let certain = Implementing {
            what: "method",
            certain: true,
        };
        let overridable = Member {
            provided: true,
            what: "method",
        };
        assert_eq!(
            found,
            vec![
                (0, s("Shape"), Interface, shape.clone()),
                (
                    1,
                    s("area"),
                    Member {
                        provided: false,
                        what: "method"
                    },
                    shape.clone()
                ),
                (
                    2,
                    s("name"),
                    Member {
                        provided: true,
                        what: "method"
                    },
                    shape.clone()
                ),
                (4, s("Base"), Type, base.clone()),
                (5, s("area"), candidate, base.clone()),
                (
                    5,
                    s("area"),
                    Member {
                        provided: false,
                        what: "method"
                    },
                    base.clone()
                ),
                (6, s("name"), certain, base.clone()),
                (6, s("name"), overridable, base.clone()),
                (7, s("toString"), certain, base.clone()),
                (7, s("toString"), overridable, base.clone()),
                (8, s("plain"), candidate, base.clone()),
                (8, s("plain"), overridable, base.clone()),
                (10, s("R"), Type, vec![s("Shape")]),
                (10, s("area"), candidate, vec![s("Shape")]),
                (10, s("area"), overridable, vec![s("Shape")]),
                (11, s("E"), Type, vec![s("Shape")]),
                (11, s("area"), candidate, vec![s("Shape")]),
                (11, s("area"), overridable, vec![s("Shape")]),
            ]
        );
    }
}

/// How Java writes what the intentions engine writes (D-514).
pub const INTENTION_SYNTAX: oxide_workbench::language::IntentionSyntax =
    oxide_workbench::language::IntentionSyntax {
        not: "!",
        and: &["&&"],
        or: &["||"],
        write_and: "&&",
        write_or: "||",
        negated: &[("<", ">="), (">", "<="), ("==", "!=")],
        flipped: &[("<", ">"), ("<=", ">="), ("==", "=="), ("!=", "!=")],
        true_: "true",
        false_: "false",
        if_else: "if ($c) {\n$i$u$t\n$i} else {\n$i$u$e\n$i}",
        return_stmt: "return $x;",
        assign_stmt: "$v = $x;",
        ternary: Some("$c ? $a : $b"),
    };

/// Surround With's templates (⌥⌘T, D-514), IntelliJ's.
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
            tail: "} while ($0);",
        },
        T {
            title: "for",
            head: "for ($0) {",
            tail: "}",
        },
        T {
            title: "try / catch",
            head: "try {",
            tail: "} catch ($0Exception e) {\n}",
        },
        T {
            title: "try / finally",
            head: "try {",
            tail: "} finally {\n$0}",
        },
        T {
            title: "try / catch / finally",
            head: "try {",
            tail: "} catch ($0Exception e) {\n} finally {\n}",
        },
        T {
            title: "synchronized",
            head: "synchronized ($0) {",
            tail: "}",
        },
        T {
            title: "Runnable",
            head: "Runnable r = () -> {$0",
            tail: "};",
        },
        T {
            title: "{ }",
            head: "{$0",
            tail: "}",
        },
    ]
};

/// Java's own intentions (D-514).
fn intentions() -> oxide_workbench::language::IntentionContribution {
    let lang: oxide_syntax::tree_sitter::Language = tree_sitter_java::LANGUAGE.into();
    oxide_workbench::language::IntentionContribution {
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
        hide_titles: Vec::new(),
    }
}

#[cfg(test)]
mod intention_tests {
    use oxide_workbench::intentions_query::apply;

    fn found(src: &str, unwrap: bool) -> Vec<(&'static str, String, String)> {
        let i = src.find('|').unwrap();
        let text = src.replacen('|', "", 1);
        let f = super::intentions();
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

    #[test]
    fn java_intentions() {
        let src = "class C {\n  int f() {\n    i|f (a < b && !c) {\n      return 1;\n    } else {\n      return 2;\n    }\n  }\n}\n";
        assert_eq!(
            one("invert-if", src),
            "class C {\n  int f() {\n    if (a >= b || c) {\n      return 2;\n    } else {\n      return 1;\n    }\n  }\n}\n"
        );
        assert_eq!(
            one("if-to-ternary", src),
            "class C {\n  int f() {\n    return a < b && !c ? 1 : 2;\n  }\n}\n"
        );
        assert_eq!(
            one("invert-ternary", "class C { int y = a > b |? a : b; }"),
            "class C { int y = a <= b ? b : a; }"
        );
        assert_eq!(
            one("de-morgan", "class C { boolean y = !(a |&& b); }"),
            "class C { boolean y = !a || !b; }"
        );
        let f = found("class C { boolean y = f() <| g(); }", false);
        assert!(
            !f.iter().any(|x| x.0 == "flip-binary"),
            "calls keep their order"
        );
        let u = found(
            "class C { void f() {\n  synchronized (x) {\n    g|();\n  }\n} }",
            true,
        );
        assert_eq!(
            (u[0].1.as_str(), u[0].2.as_str()),
            (
                "Unwrap 'synchronized...'",
                "class C { void f() {\n  g();\n} }"
            )
        );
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
