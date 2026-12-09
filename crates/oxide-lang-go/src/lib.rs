//! Go (D-410): the language, as GoLand shows it.
//!
//! - **Grammars:** tree-sitter-go for `.go`; go.mod, go.sum and go.work
//!   (their parsers vendored, `grammar/`, built by `build.rs`, D-400) by
//!   their file names.
//! - **Highlighting:** curated queries in GoLand's colours (`queries/`):
//!   declarations, calls and built-ins, types, type parameters, package
//!   names, constants and fields; module paths and versions in go.mod.
//! - **Structure:** functions, methods and types fold and are symbols;
//!   `//` and `/* */` comments; imports fold.
//! - **Language server:** gopls, from PATH, `$GOBIN`, `$GOPATH/bin` or
//!   `~/go/bin` (where `go install` puts it; an app started from the
//!   Finder has a short PATH); without it, a notification says how to
//!   install it. Rooted at the nearest `go.work`, else `go.mod`.
//! - **Running and tests** (D-412): the gutter's ▶ on `main`, tests,
//!   benchmarks, fuzz tests, examples and a test file's `package` line;
//!   the Go configuration type (`run.rs`), test results from `go test
//!   -json`.
//! - **Debugging** (D-416): Delve (`dlv dap`, over TCP), found as gopls
//!   is; it builds what it debugs.

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod tooling;

pub mod run;
mod runnables;
mod toolchain;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, DebugAdapter, DebugTransport, FileIcon, FileTypeContribution,
    GrammarContribution, Language, LanguageContributions, LanguageServer, RunnablesContribution,
    repository_root, standard_semantic_capture,
};

const GO: &str = include_str!("../queries/go.scm");
/// `regexp`'s patterns as regular expressions (D-531).
const GO_INJECTIONS: &str = include_str!("../queries/injections.scm");
/// The shapes OxIDE's own intentions work on (D-511).
const INTENTIONS: &str = include_str!("../queries/intentions.scm");
/// Interfaces and what implements them (D-497).
const HIERARCHY: &str = include_str!("../queries/hierarchy.scm");
const GOMOD: &str = include_str!("../queries/gomod.scm");
const GOSUM: &str = include_str!("../queries/gosum.scm");
const GOWORK: &str = include_str!("../queries/gowork.scm");

unsafe extern "C" {
    fn tree_sitter_gomod() -> *const ();
    fn tree_sitter_gosum() -> *const ();
    fn tree_sitter_gowork() -> *const ();
}

// SAFETY: the generated parsers' entry points, returning their static
// `TSLanguage`s, as every grammar crate wraps them.
const GOMOD_LANGUAGE: tree_sitter_language::LanguageFn =
    unsafe { tree_sitter_language::LanguageFn::from_raw(tree_sitter_gomod) };
const GOSUM_LANGUAGE: tree_sitter_language::LanguageFn =
    unsafe { tree_sitter_language::LanguageFn::from_raw(tree_sitter_gosum) };
const GOWORK_LANGUAGE: tree_sitter_language::LanguageFn =
    unsafe { tree_sitter_language::LanguageFn::from_raw(tree_sitter_gowork) };

/// The extensions Go's files are treated as: `.go`, and go.mod's, go.sum's
/// and go.work's by their names (D-396).
const ALL: &[&str] = &["go", "gomod", "gosum", "gowork"];

/// A Go file's module root: the nearest `go.work`, else `go.mod`, else the
/// repository's.
pub fn module_root(file: &Path) -> Option<PathBuf> {
    let up = |name: &str| {
        file.ancestors()
            .skip(1)
            .find(|d| d.join(name).is_file())
            .map(Path::to_path_buf)
    };
    up("go.work")
        .or_else(|| up("go.mod"))
        .or_else(|| repository_root(file))
}

/// Where `go install` put a program, when it isn't on PATH: `$GOBIN`, then
/// `$GOPATH`'s `bin` folders (searched here; `~/go/bin` is the server's
/// home folder).
fn go_bin(command: &str, _root: &Path) -> Option<String> {
    if oxide_workbench::agents::find_program(command).is_some() {
        return None;
    }
    let mut dirs: Vec<PathBuf> = std::env::var_os("GOBIN")
        .map(PathBuf::from)
        .into_iter()
        .collect();
    if let Some(gopath) = std::env::var_os("GOPATH") {
        dirs.extend(std::env::split_paths(&gopath).map(|p| p.join("bin")));
    }
    dirs.into_iter()
        .map(|d| d.join(command))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

/// Delve: on PATH, else where `go install` put it (`$GOBIN`, `$GOPATH/bin`,
/// `~/go/bin`).
fn dlv() -> String {
    // OxIDE's copy or one on PATH (D-575: a bare name would miss OxIDE's).
    if let Some(p) =
        oxide_workbench::agents::find_program(if cfg!(windows) { "dlv.exe" } else { "dlv" })
    {
        return p.to_string_lossy().into_owned();
    }
    if let Some(p) = go_bin("dlv", Path::new("/")) {
        return p;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match home.map(|h| h.join("go/bin/dlv")).filter(|p| p.is_file()) {
        Some(p) => p.to_string_lossy().into_owned(),
        None => "dlv".into(),
    }
}

pub struct Go;

impl Language for Go {
    fn profiles(&self) -> Vec<Box<dyn oxide_workbench::profile::LanguageProfile>> {
        vec![Box::new(tooling::go::GoProfile)]
    }

    fn id(&self) -> &'static str {
        "go"
    }

    fn name(&self) -> &'static str {
        "Go"
    }

    fn contributions(&self) -> LanguageContributions {
        let ft = |extension, names: Vec<&'static str>| FileTypeContribution {
            extension,
            names,
            interpreters: Vec::new(),
        };
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // How statements end, for Complete Current Statement (D-587).
            statements: vec![oxide_workbench::language::StatementsContribution {
                extensions: vec!["go"],
                end: None,
                blocks: vec!["if", "else", "for", "switch", "select", "func", "type"],
            }],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                vec!["go"],
                &['"', '\'', '`'],
            )],
            // The gutter's implements / implemented markers (D-497).
            hierarchy: vec![hierarchy()],
            // ⌥Enter without gopls's browsers and commands, which aren't
            // edits (D-504, D-506). OxIDE's own Go intentions come later.
            // OxIDE's own ⌥Enter intentions; gopls's browsers and commands
            // kept out of the list (D-504, D-511).
            intentions: intentions(),
            intention_catalogue: intention_catalogue(),
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "Go File",
                extension: "go",
            }],
            grammars: vec![
                GrammarContribution {
                    names: vec!["go", "golang"],
                    extensions: vec!["go"],
                    make: Arc::new(go),
                },
                GrammarContribution {
                    names: vec!["gomod", "go.mod"],
                    extensions: vec!["gomod"],
                    make: Arc::new(gomod),
                },
                GrammarContribution {
                    names: vec!["gosum", "go.sum"],
                    extensions: vec!["gosum"],
                    make: Arc::new(gosum),
                },
                GrammarContribution {
                    names: vec!["gowork", "go.work"],
                    extensions: vec!["gowork"],
                    make: Arc::new(gowork),
                },
            ],
            file_types: vec![
                ft("gomod", vec!["go.mod"]),
                ft("gosum", vec!["go.sum", "go.work.sum"]),
                ft("gowork", vec!["go.work"]),
            ],
            language_servers: vec![LanguageServer {
                language_id: "go",
                extensions: vec!["go", "gomod", "gowork"],
                // go.mod and go.work are their own languages to gopls.
                document_languages: vec![("gomod", "go.mod"), ("gowork", "go.work")],
                command: "gopls".into(),
                args: Vec::new(),
                npx_package: None,
                home_dirs: vec!["go/bin"],
                program_for: Some(go_bin),
                launch_for: None,
                init_for: None,
                install_hint: Some(
                    "install it from Settings ▸ Components, or go install golang.org/x/tools/gopls@latest",
                ),
                init_options: None,
                settings: serde_json::json!({ "gopls": {
                    "semanticTokens": true,
                    "usePlaceholders": true,
                    "hints": {
                        "parameterNames": true,
                        "assignVariableTypes": true,
                        "compositeLiteralFields": true,
                    },
                } }),
                on_start: None,
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: module_root,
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
                extensions: ALL.to_vec(),
                line: Some("//"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            // OpenIDEA's go.mod, go.work, test and lock icons (D-1128).
            file_icons: vec![
                FileIcon {
                    names: vec!["*_test.go"],
                    extensions: vec![],
                    icon: bundled(include_bytes!("../icons/goTest.svg")),
                },
                FileIcon {
                    names: vec!["go.work.sum"],
                    extensions: vec!["gosum"],
                    icon: bundled(include_bytes!("../icons/lock.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["gomod"],
                    icon: bundled(include_bytes!("../icons/goMod.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["gowork"],
                    icon: bundled(include_bytes!("../icons/goWork.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["go"],
                    icon: icon(),
                },
            ],
            runnables: vec![RunnablesContribution {
                language: "go",
                extensions: vec!["go"],
                find: Arc::new(runnables::find),
            }],
            config_types: vec![run::config_type(Some(icon()))],
            // Delve (D-416): `dlv dap` listens on TCP and says where.
            debug_adapters: vec![DebugAdapter {
                force_step_into: None,
                jump: None,
                continue_threads: None,
                tune: None,
                language: "go",
                extensions: vec!["go"],
                adapter_id: "go",
                command: |_| dlv(),
                args: vec!["dap", "--listen=127.0.0.1:0"],
                transport: DebugTransport::Listens,
                exception_filters: Vec::new(),
                launch: |_| serde_json::json!({}),
                console: None,
                attach: None,
            }],
            // Go's bundle (D-575): the toolchain, then what `go install`
            // puts in OxIDE's folder with it.
            components: vec![
                oxide_workbench::components::Component {
                    id: "go",
                    name: "Go",
                    description: "Go's toolchain: go, gofmt",
                    language: "Go",
                    command: "go",
                    source: oxide_workbench::components::Source::Latest {
                        find: toolchain::latest,
                    },
                    home: "https://go.dev/dl/",
                    kind: oxide_workbench::components::Kind::Runtime,
                    provides: vec!["gofmt"],
                    search: vec!["/usr/local/go/bin"],
                    ..Default::default()
                },
                oxide_workbench::components::Component {
                    id: "gopls",
                    name: "gopls",
                    description: "Go's language server",
                    language: "Go",
                    command: "gopls",
                    source: oxide_workbench::components::Source::Command {
                        program: "go",
                        args: vec!["install", "golang.org/x/tools/gopls@latest"],
                        env: vec![("GOBIN", "{bin}")],
                    },
                    home: "https://pkg.go.dev/golang.org/x/tools/gopls",
                    requires: vec!["go"],
                    ..Default::default()
                },
                oxide_workbench::components::Component {
                    id: "dlv",
                    name: "Delve",
                    description: "Go's debugger",
                    language: "Go",
                    command: "dlv",
                    source: oxide_workbench::components::Source::Command {
                        program: "go",
                        args: vec!["install", "github.com/go-delve/delve/cmd/dlv@latest"],
                        env: vec![("GOBIN", "{bin}")],
                    },
                    home: "https://github.com/go-delve/delve",
                    kind: oxide_workbench::components::Kind::Debugger,
                    requires: vec!["go"],
                    search: vec!["~/go/bin"],
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }
}

fn icon() -> oxide_render::Icon {
    bundled(include_bytes!("../icons/go.svg"))
}

/// A bundled icon (our own SVGs: parsing can't fail at run time).
fn bundled(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub(crate) fn grammar() -> Result<oxide_syntax::Grammar, String> {
    go()
}

fn go() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("Go", tree_sitter_go::LANGUAGE.into(), GO)?
        .with_scopes(&[
            "function_declaration",
            "method_declaration",
            "type_declaration",
            "func_literal",
        ])
        .with_folds(
            &["import_declaration", "const_declaration", "var_declaration"],
            &["comment"],
        )
        .with_symbols(&[
            ("function_declaration", "()"),
            ("method_declaration", "()"),
            ("type_spec", ""),
        ])
        .with_injections(GO_INJECTIONS)
}

fn gomod() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("go.mod", GOMOD_LANGUAGE.into(), GOMOD)?
            .with_folds(&["require_directive", "replace_directive"], &["comment"]),
    )
}

fn gosum() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("go.sum", GOSUM_LANGUAGE.into(), GOSUM)
}

fn gowork() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("go.work", GOWORK_LANGUAGE.into(), GOWORK)?
            .with_folds(&["use_directive"], &["comment"]),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::tree_sitter::Parser;
    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammars_and_queries_load() {
        for g in Go.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    fn parses(language: oxide_syntax::tree_sitter::Language, text: &str) {
        let mut p = Parser::new();
        p.set_language(&language).unwrap();
        let t = p.parse(text, None).unwrap();
        assert!(!t.root_node().has_error(), "{}", t.root_node().to_sexp());
    }

    /// The vendored parsers read real files (go.work's is ABI 13).
    #[test]
    fn module_files_parse() {
        parses(
            GOMOD_LANGUAGE.into(),
            "module example.com/app\n\ngo 1.23\n\ntoolchain go1.23.5\n\nrequire (\n\tgolang.org/x/text v0.14.0\n\tgithub.com/google/uuid v1.6.0 // indirect\n)\n\nreplace example.com/lib => ../lib\n",
        );
        parses(
            GOSUM_LANGUAGE.into(),
            "github.com/google/uuid v1.6.0 h1:NIvaJDMOsjHA8n1jAhLSgzrAzy1Hgr+hNrb57e+94F0=\ngithub.com/google/uuid v1.6.0/go.mod h1:TIyPZe4MgqvfeYDBFedMoGGpEw/LqOeaOT+nhxU+yHo=\n",
        );
        parses(
            GOWORK_LANGUAGE.into(),
            "go 1.23\n\nuse (\n\t./app\n\t./lib\n)\n",
        );
    }

    fn captures(src: &str) -> Vec<(String, String)> {
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(go().unwrap()), &Languages::none(), &rope);
        let rows = doc.highlight_lines(&rope, 0..rope.len_lines());
        let names = doc.grammar().capture_names();
        rows.iter()
            .enumerate()
            .flat_map(|(r, spans)| {
                let line = rope.line(r).to_string();
                spans
                    .iter()
                    .map(|s| {
                        (
                            line[s.bytes.clone()].to_string(),
                            names[s.capture as usize].to_string(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    /// What the curated query colours, and the symbols.
    #[test]
    fn highlights_and_symbols() {
        let src = "package main\n\nimport \"fmt\"\n\nconst Max = 10\n\ntype Greeter[T any] struct {\n\tName string\n}\n\nfunc (g Greeter[T]) Greet() string {\n\treturn fmt.Sprintf(\"hi %s\", g.Name)\n}\n\nfunc main() {\n\tn := len([]int{1})\n\tGreeter[int]{Name: \"x\"}.Greet()\n\t_ = n\n}\n";
        let all = captures(src);
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("main"), Some("module"), "the package: {all:?}");
        assert_eq!(cap("Greeter"), Some("type"), "{all:?}");
        assert_eq!(cap("T"), Some("type.parameter"), "{all:?}");
        assert_eq!(cap("Max"), Some("constant"), "{all:?}");
        assert_eq!(cap("Greet"), Some("function.method"), "{all:?}");
        assert_eq!(cap("len"), Some("function.builtin"), "{all:?}");
        assert_eq!(cap("Name"), Some("property"), "{all:?}");
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(go().unwrap()), &Languages::none(), &rope);
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(top, ["Greeter", "Greet()", "main()"]);
    }
}

/// Go's hierarchy finder (D-497): gopls's implementation answers both ways,
/// up (a type or method → the interfaces it satisfies) and down.
fn hierarchy() -> oxide_workbench::language::HierarchyContribution {
    oxide_workbench::language::HierarchyContribution::from_query(
        vec!["go"],
        tree_sitter_go::LANGUAGE.into(),
        HIERARCHY,
    )
    .expect("the bundled hierarchy query compiles")
    .up(oxide_workbench::language::UpStrategy::Implementation)
}

#[cfg(test)]
mod hierarchy_tests {
    use oxide_workbench::language::HierarchyKind::{self, *};

    #[test]
    fn interfaces_types_and_methods() {
        let src = "package p\n\ntype Named interface {\n\tName() string\n}\n\ntype Shape interface {\n\tNamed\n\tio.Reader\n\tArea() float64\n}\n\ntype Square struct{ side float64 }\n\ntype ID int\n\nfunc (s *Square) Area() float64 { return s.side }\nfunc free() {}\n";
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
        let candidate = |what| Implementing {
            what,
            certain: false,
        };
        assert_eq!(
            found,
            vec![
                (2, s("Named"), Interface, vec![]),
                (
                    3,
                    s("Name"),
                    Member {
                        provided: false,
                        what: "method"
                    },
                    vec![]
                ),
                (6, s("Shape"), Interface, vec![s("Named"), s("Reader")]),
                (
                    9,
                    s("Area"),
                    Member {
                        provided: false,
                        what: "method"
                    },
                    vec![s("Named"), s("Reader")]
                ),
                (12, s("Square"), candidate("type"), vec![]),
                (14, s("ID"), candidate("type"), vec![]),
                (16, s("Area"), candidate("method"), vec![]),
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
        if_else: "if $c {\n$i$u$t\n$i} else {\n$i$u$e\n$i}",
        return_stmt: "return $x",
        assign_stmt: "$v = $x",
        ternary: None,
    };

/// Surround With's templates (⌥⌘T, D-511).
const SURROUND: &[oxide_workbench::language::SurroundTemplate] = {
    use oxide_workbench::language::SurroundTemplate as T;
    &[
        T {
            title: "if",
            head: "if $0 {",
            tail: "}",
        },
        T {
            title: "if / else",
            head: "if $0 {",
            tail: "} else {\n}",
        },
        T {
            title: "for",
            head: "for $0 {",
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
    let lang: oxide_syntax::tree_sitter::Language = tree_sitter_go::LANGUAGE.into();
    vec![I {
        extensions: vec!["go"],
        find: oxide_workbench::intentions_query::finder(lang.clone(), INTENTIONS, INTENTION_SYNTAX)
            .expect("bundled intentions query compiles"),
        hide_kinds: vec![
            "source.assembly",
            "source.doc",
            "source.freesymbols",
            "source.splitPackage",
            "source.toggleCompilerOptDetails",
            "source.addTest",
            "gopls.doc.features",
        ],
        surround: SURROUND.to_vec(),
        unwrap: Some(
            oxide_workbench::intentions_query::unwrapper(lang, INTENTIONS)
                .expect("bundled intentions query compiles"),
        ),
        find_at: None,
        hide_titles: Vec::new(),
    }]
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
    fn go_intentions() {
        let src = "func f() {\n\ti|f a < b && !c {\n\t\tx()\n\t} else {\n\t\ty()\n\t}\n}\n";
        assert_eq!(
            one("go", "invert-if", src),
            "func f() {\n\tif a >= b || c {\n\t\ty()\n\t} else {\n\t\tx()\n\t}\n}\n"
        );
        assert_eq!(
            one(
                "go",
                "merge-ifs",
                "func f() {\n\ti|f a {\n\t\tif b || c {\n\t\t\tgo1()\n\t\t}\n\t}\n}\n"
            ),
            "func f() {\n\tif a && (b || c) {\n\t\tgo1()\n\t}\n}\n"
        );
        let ids: Vec<_> = at(
            "go",
            "func f() {\n\ti|f x := g(); x {\n\t\tif b {\n\t\t\th()\n\t\t}\n\t}\n}\n",
        )
        .into_iter()
        .map(|x| x.0)
        .collect();
        assert!(!ids.contains(&"merge-ifs"), "the initializer would be lost");
        assert_eq!(one("go", "flip-binary", "var v = a <| b"), "var v = b > a");
        assert_eq!(
            one("go", "de-morgan", "var v = a |&& b"),
            "var v = !(!a || !b)"
        );
        assert_eq!(
            unwrap("go", "func f() {\n\tfor x {\n\t\tg|()\n\t}\n}\n")[0],
            (
                "Unwrap 'for...'".to_string(),
                "func f() {\n\tg()\n}\n".to_string()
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
