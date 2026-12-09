//! C and C++ (D-401): tree-sitter-c and
//! tree-sitter-cpp with curated queries in CLion's colours (C++'s query is
//! its own patterns, then C's, as upstream's), functions, types and
//! namespaces folding and as symbols, `//` and `/* */` comments,
//! IntelliJ's icons, and clangd: PATH first, then where macOS's Command
//! Line Tools, Xcode and Homebrew's LLVM put it (an app started from the
//! Finder has a short PATH). Headers (`.h`) are read as C++, as CLion
//! does.

use std::path::Path;
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
    LanguageServer, repository_root, standard_semantic_capture,
};

const C: &str = include_str!("../queries/c.scm");
const CPP: &str = include_str!("../queries/cpp.scm");
/// The shapes OxIDE's own intentions work on (D-511).
const INTENTIONS: &str = include_str!("../queries/intentions.scm");
const INTENTIONS_C: &str = include_str!("../queries/intentions-c.scm");

pub mod includes;
/// C++'s class hierarchy (D-498).
const HIERARCHY: &str = include_str!("../queries/hierarchy.scm");

/// C's highlight query, for grammars that extend C's (GLSL, D-405).
pub const C_HIGHLIGHTS: &str = C;
/// C++'s own patterns (C's follow them), for grammars on C++'s (Metal).
pub const CPP_HIGHLIGHTS: &str = CPP;
const C_EXTENSIONS: &[&str] = &["c"];
const CPP_EXTENSIONS: &[&str] = &[
    "cpp", "cc", "cxx", "c++", "hpp", "hh", "hxx", "h++", "ipp", "tpp", "inl", "h",
];
const HEADERS: &[&str] = &["h", "hpp", "hh", "hxx", "h++"];

/// Where clangd is when it isn't on PATH (macOS, Homebrew, Linux).
const CLANGD_PLACES: &[&str] = &[
    "/Library/Developer/CommandLineTools/usr/bin/clangd",
    "/Applications/Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/bin/clangd",
    "/opt/homebrew/opt/llvm/bin/clangd",
    "/usr/local/opt/llvm/bin/clangd",
    "/usr/bin/clangd",
];

fn clangd(command: &str, _root: &Path) -> Option<String> {
    if oxide_workbench::agents::find_program(command).is_some() {
        return None;
    }
    CLANGD_PLACES
        .iter()
        .find(|p| Path::new(p).is_file())
        .map(|p| p.to_string())
}

pub struct CFamily;

impl Language for CFamily {
    fn id(&self) -> &'static str {
        "c"
    }

    fn name(&self) -> &'static str {
        "C/C++"
    }

    fn contributions(&self) -> LanguageContributions {
        let all: Vec<&str> = C_EXTENSIONS.iter().chain(CPP_EXTENSIONS).copied().collect();
        let sources: Vec<&str> = CPP_EXTENSIONS
            .iter()
            .copied()
            .filter(|e| !HEADERS.contains(e))
            .collect();
        LanguageContributions {
            // Its words for the spellchecker (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // How statements end, for Complete Current Statement (D-587).
            statements: vec![oxide_workbench::language::StatementsContribution {
                extensions: [C_EXTENSIONS, CPP_EXTENSIONS].concat(),
                end: Some(';'),
                blocks: vec![
                    "if",
                    "else",
                    "while",
                    "for",
                    "do",
                    "switch",
                    "struct",
                    "class",
                    "namespace",
                    "enum",
                ],
            }],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                [C_EXTENSIONS, CPP_EXTENSIONS].concat(),
                &['"', '\''],
            )],
            // OxIDE's own ⌥Enter intentions, Surround With, Unwrap (D-511).
            intentions: intentions(),
            intention_catalogue: intention_catalogue(),
            // The gutter's implements / implemented markers, for C++ (C
            // has no classes; D-498).
            hierarchy: vec![hierarchy()],
            // New ▸ in the project view (D-426).
            new_files: vec![
                oxide_workbench::language::NewFileType {
                    title: "C File",
                    extension: "c",
                },
                oxide_workbench::language::NewFileType {
                    title: "C++ File",
                    extension: "cpp",
                },
                oxide_workbench::language::NewFileType {
                    title: "C/C++ Header",
                    extension: "h",
                },
            ],
            grammars: vec![
                GrammarContribution {
                    names: vec!["c"],
                    extensions: C_EXTENSIONS.to_vec(),
                    make: Arc::new(c),
                },
                GrammarContribution {
                    names: vec!["cpp", "c++", "cxx", "objcpp"],
                    extensions: CPP_EXTENSIONS.to_vec(),
                    make: Arc::new(cpp),
                },
            ],
            language_servers: vec![LanguageServer {
                language_id: "cpp",
                extensions: all.clone(),
                command: "clangd".into(),
                args: vec!["--background-index", "--header-insertion=never"],
                npx_package: None,
                document_languages: vec![("c", "c")],
                home_dirs: Vec::new(),
                program_for: Some(clangd),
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
                extensions: all,
                line: Some("//"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            file_icons: vec![
                FileIcon {
                    names: vec![],
                    extensions: C_EXTENSIONS.to_vec(),
                    icon: oxide_render::Icon::from_svg(include_bytes!("../icons/c.svg"))
                        .expect("bundled icon is valid SVG"),
                },
                FileIcon {
                    names: vec![],
                    extensions: HEADERS.to_vec(),
                    icon: oxide_render::Icon::from_svg(include_bytes!("../icons/h.svg"))
                        .expect("bundled icon is valid SVG"),
                },
                FileIcon {
                    names: vec![],
                    extensions: sources,
                    icon: oxide_render::Icon::from_svg(include_bytes!("../icons/cpp.svg"))
                        .expect("bundled icon is valid SVG"),
                },
            ],
            ..Default::default()
        }
    }
}

const SCOPES: &[&str] = &[
    "function_definition",
    "struct_specifier",
    "union_specifier",
    "enum_specifier",
    "class_specifier",
    "namespace_definition",
];
const SYMBOLS: &[(&str, &str)] = &[
    ("function_definition", ""),
    ("struct_specifier", ""),
    ("union_specifier", ""),
    ("enum_specifier", ""),
    ("class_specifier", ""),
    ("namespace_definition", ""),
];

fn c() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("C", tree_sitter_c::LANGUAGE.into(), C)?
            .with_scopes(SCOPES)
            .with_folds(
                &["preproc_if", "preproc_ifdef"],
                &["comment", "preproc_include"],
            )
            .with_doc_comments(&["///"])
            .with_symbols(SYMBOLS),
    )
}

fn cpp() -> Result<oxide_syntax::Grammar, String> {
    let query = format!("{CPP}\n{C}");
    Ok(
        oxide_syntax::Grammar::new("C++", tree_sitter_cpp::LANGUAGE.into(), &query)?
            .with_scopes(SCOPES)
            .with_folds(
                &["preproc_if", "preproc_ifdef"],
                &["comment", "preproc_include"],
            )
            .with_doc_comments(&["///"])
            .with_symbols(SYMBOLS),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grammars_and_queries_load() {
        for g in CFamily.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }
}

/// C++'s hierarchy finder (D-498): up by the base classes' definitions and
/// a member by name, down by clangd's implementations.
fn hierarchy() -> oxide_workbench::language::HierarchyContribution {
    oxide_workbench::language::HierarchyContribution::from_query(
        CPP_EXTENSIONS.to_vec(),
        tree_sitter_cpp::LANGUAGE.into(),
        HIERARCHY,
    )
    .expect("the bundled hierarchy query compiles")
}

#[cfg(test)]
mod hierarchy_tests {
    use oxide_workbench::language::HierarchyKind::{self, *};

    #[test]
    fn classes_virtuals_and_overrides() {
        let src = "\
struct Named {
  virtual std::string name() const = 0;
};
class Base : public Named, protected ns::Other<int> {
public:
  virtual double area() const = 0;
  std::string name() const override { return \"b\"; }
  virtual std::string describe() const { return \"\"; }
  void plain();
};
class Square final : public Base {
  double area() const override;
};
struct Plain { void f(); };
double Square::area() const { return 1; }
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
        let bases = vec![s("Named"), s("Other")];
        let candidate = Implementing {
            what: "method",
            certain: false,
        };
        let certain = Implementing {
            what: "method",
            certain: true,
        };
        assert_eq!(
            found,
            vec![
                (0, s("Named"), Type, vec![]),
                (
                    1,
                    s("name"),
                    Member {
                        provided: false,
                        what: "method"
                    },
                    vec![]
                ),
                (3, s("Base"), Type, bases.clone()),
                (5, s("area"), candidate, bases.clone()),
                (
                    5,
                    s("area"),
                    Member {
                        provided: false,
                        what: "method"
                    },
                    bases.clone()
                ),
                (6, s("name"), certain, bases.clone()),
                (7, s("describe"), candidate, bases.clone()),
                (
                    7,
                    s("describe"),
                    Member {
                        provided: true,
                        what: "method"
                    },
                    bases.clone()
                ),
                (8, s("plain"), candidate, bases.clone()),
                (10, s("Square"), Type, vec![s("Base")]),
                (11, s("area"), certain, vec![s("Base")]),
                (13, s("Plain"), Type, vec![]),
            ]
        );
    }
}

/// How the language writes what the intentions engine writes (D-511).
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

/// Surround With's templates (⌥⌘T, D-511).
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
            title: "{ }",
            head: "{$0",
            tail: "}",
        },
    ]
};

/// The language's own intentions (D-511).
fn intentions() -> Vec<oxide_workbench::language::IntentionContribution> {
    use oxide_workbench::language::IntentionContribution as I;
    [
        (C_EXTENSIONS, tree_sitter_c::LANGUAGE, INTENTIONS_C),
        (CPP_EXTENSIONS, tree_sitter_cpp::LANGUAGE, INTENTIONS),
    ]
    .into_iter()
    .map(|(exts, lang, query)| {
        let lang: oxide_syntax::tree_sitter::Language = lang.into();
        I {
            extensions: exts.to_vec(),
            find: {
                let shared = oxide_workbench::intentions_query::finder(
                    lang.clone(),
                    query,
                    INTENTION_SYNTAX,
                )
                .expect("bundled intentions query compiles");
                let cpp = exts.contains(&"cpp");
                std::sync::Arc::new(move |text: &str, at: std::ops::Range<usize>| {
                    let mut out = shared(text, at.clone());
                    // C++'s standard library (clangd offers no include
                    // here, D-504).
                    if cpp {
                        out.extend(includes::find(text, at));
                    }
                    out
                })
            },
            hide_kinds: Vec::new(),
            surround: SURROUND.to_vec(),
            unwrap: Some(
                oxide_workbench::intentions_query::unwrapper(lang, query)
                    .expect("bundled intentions query compiles"),
            ),
            find_at: None,
            hide_titles: Vec::new(),
        }
    })
    .collect()
}

#[cfg(test)]
mod intention_tests {
    use oxide_workbench::intentions_query::apply;

    fn at(ext: &str, src: &str) -> Vec<(&'static str, String)> {
        let i = src.find('|').unwrap();
        let text = src.replacen('|', "", 1);
        let all = super::intentions();
        let f = all.iter().find(|f| f.extensions.contains(&ext)).unwrap();
        (f.find)(&text, i..i)
            .into_iter()
            .map(|x| (x.id, apply(&text, &x.edits)))
            .collect()
    }

    fn one(ext: &str, id: &str, src: &str) -> String {
        let found = at(ext, src);
        found
            .iter()
            .find(|(i, _)| *i == id)
            .unwrap_or_else(|| panic!("no {id} in {found:?}"))
            .1
            .clone()
    }

    fn unwrap(ext: &str, src: &str) -> Vec<(String, String)> {
        let i = src.find('|').unwrap();
        let text = src.replacen('|', "", 1);
        let all = super::intentions();
        let f = all.iter().find(|f| f.extensions.contains(&ext)).unwrap();
        (f.unwrap.as_ref().unwrap())(&text, i..i)
            .into_iter()
            .map(|x| (x.title, apply(&text, &x.edits)))
            .collect()
    }

    #[test]
    fn c_and_cpp_intentions() {
        for ext in ["c", "cpp", "h"] {
            let src = "int f() {\n  i|f (a < b && !c) {\n    return 1;\n  } else {\n    return 2;\n  }\n}\n";
            assert_eq!(
                one(ext, "invert-if", src),
                "int f() {\n  if (a >= b || c) {\n    return 2;\n  } else {\n    return 1;\n  }\n}\n",
                "{ext}"
            );
            assert_eq!(
                one(ext, "if-to-ternary", src),
                "int f() {\n  return a < b && !c ? 1 : 2;\n}\n",
                "{ext}"
            );
            assert_eq!(
                one(ext, "invert-ternary", "int y = a > b |? a : b;"),
                "int y = a <= b ? b : a;"
            );
            assert_eq!(
                one(ext, "de-morgan", "int y = !(a |&& b);"),
                "int y = !a || !b;"
            );
            let ids: Vec<_> = at(ext, "int y = f() <| g();")
                .into_iter()
                .map(|x| x.0)
                .collect();
            assert!(!ids.contains(&"flip-binary"), "calls keep their order");
            assert_eq!(
                unwrap(ext, "void f() {\n  while (x) {\n    g|();\n  }\n}\n")[0].1,
                "void f() {\n  g();\n}\n"
            );
        }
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
const OWN_INTENTIONS: &[(&str, &str, &str)] = &[(
    "add-include",
    "Add #include",
    "A name the file uses that a standard header declares: adds that header's #include.",
)];
