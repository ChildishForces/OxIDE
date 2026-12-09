//! C# (D-456): the language, as Rider shows it.
//!
//! - **Grammar:** tree-sitter-c-sharp for `.cs` and C# scripts (`.csx`).
//! - **Highlighting:** a curated query in Rider's Darcula colours
//!   (`queries/`): declarations, calls, types, properties, fields, enum
//!   members, attributes, `///` doc comments, contextual keywords,
//!   interpolated strings, preprocessor lines and .NET 10's file-based app
//!   directives (`#:package`).
//! - **Structure:** namespaces, types and their members fold, are sticky
//!   headers and are symbols; `//`, `///` and `/* */` comments; `using`s
//!   fold together.
//! - **Language server:** Roslyn's (`roslyn-language-server`, the server
//!   VS Code's C# extension runs; MIT), installed as a .NET tool from
//!   Microsoft's `vs-impl` feed, or VS Code's copy. It's started through
//!   `dotnet` (its app host can't find a .NET that isn't in the default
//!   place, as Homebrew's isn't) and loads nothing until it's told what to:
//!   the root's solution (`.sln`, `.slnx`) or else its projects are sent it
//!   once it's initialized (`on_start`). Rooted at the nearest solution,
//!   else project, else the repository.
//! - **Running and tests** (D-457): the gutter's ▶ on `Main`, top-level
//!   statements, xUnit/NUnit/MSTest tests and their classes; the .NET
//!   configuration type (`run.rs`), test results from `dotnet test`'s
//!   console logger.
//! - **Debugging** (D-458): netcoredbg. A program is built
//!   (`dotnet build -getProperty:TargetPath`) and its assembly launched;
//!   tests run under `dotnet test` with VSTest's host waiting for a
//!   debugger, which is attached to it.

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod tooling;

pub mod run;
mod runnables;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, DebugAdapter, DebugTransport, FileIcon, FileTypeContribution,
    GrammarContribution, Language, LanguageContributions, LanguageServer, RunnablesContribution,
    repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
/// The shapes OxIDE's own intentions work on (D-511).
const INTENTIONS: &str = include_str!("../queries/intentions.scm");
/// What implements and overrides what (D-494).
const HIERARCHY: &str = include_str!("../queries/hierarchy.scm");
const EXTENSIONS: &[&str] = &["cs", "csx"];
/// How to install Roslyn's server, said when it isn't found.
const INSTALL: &str = "dotnet tool install -g roslyn-language-server --prerelease --add-source https://pkgs.dev.azure.com/azure-public/vside/_packaging/vs-impl/nuget/v3/index.json";

fn icon() -> oxide_render::Icon {
    oxide_render::Icon::from_svg(include_bytes!("../icons/csharp.svg"))
        .expect("bundled icon is valid SVG")
}

fn has_ext(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.contains(&e))
}

/// The files in `dir` (not below) with one of `exts`, sorted.
pub fn files_with(dir: &Path, exts: &[&str]) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && has_ext(p, exts))
        .collect();
    found.sort();
    found
}

/// A C# file's root: the nearest folder above it with a solution, else
/// with a project, else the repository's.
pub fn dotnet_root(file: &Path) -> Option<PathBuf> {
    let up = |exts: &[&str]| {
        file.ancestors()
            .skip(1)
            .find(|d| !files_with(d, exts).is_empty())
            .map(Path::to_path_buf)
    };
    up(&["sln", "slnx"])
        .or_else(|| up(&["csproj"]))
        .or_else(|| repository_root(file))
}

/// The projects under `root`, a few folders deep, skipping build output
/// and dependencies.
pub fn projects_under(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
        out.extend(files_with(dir, &["csproj"]));
        if depth == 0 {
            return;
        }
        let mut dirs: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    !n.starts_with('.') && !matches!(n, "bin" | "obj" | "node_modules")
                })
            })
            .collect();
        dirs.sort();
        for d in dirs {
            walk(&d, depth - 1, out);
        }
    }
    let mut out = Vec::new();
    walk(root, 4, &mut out);
    out
}

/// What Roslyn's server is told to load at `root`: its solution (the first
/// by name, `.slnx` or `.sln`), else its projects.
pub(crate) fn open_at(root: &Path) -> Vec<(&'static str, serde_json::Value)> {
    let uri = |p: &Path| oxide_lsp::path_to_uri(p);
    if let Some(sln) = files_with(root, &["slnx", "sln"]).first() {
        return vec![("solution/open", serde_json::json!({ "solution": uri(sln) }))];
    }
    let projects: Vec<String> = projects_under(root).iter().map(|p| uri(p)).collect();
    if projects.is_empty() {
        return Vec::new();
    }
    vec![("project/open", serde_json::json!({ "projects": projects }))]
}

/// The newest folder in `dir` by version-ish name (`5.15.0-1.26577.1`).
fn newest(dir: &Path) -> Option<PathBuf> {
    let key = |p: &PathBuf| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        name.split(['.', '-'])
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .max_by_key(key)
}

/// Roslyn's server's assembly: the .NET tool's (its newest version), else
/// VS Code's C# extension's.
fn server_dll(home: &Path) -> Option<PathBuf> {
    let store = home.join(".dotnet/tools/.store/roslyn-language-server");
    let tool = newest(&store).and_then(|v| {
        // `<version>/roslyn-language-server.<rid>/<version>/tools/<tfm>/<rid>/`
        let inner = std::fs::read_dir(&v)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("roslyn-language-server"))
            })?;
        let tools = newest(&inner)?.join("tools");
        let tfm = newest(&tools)?;
        let rid = newest(&tfm)?;
        Some(rid.join("roslyn-language-server.dll")).filter(|p| p.is_file())
    });
    tool.or_else(|| {
        let exts = home.join(".vscode/extensions");
        let mut csharp: Vec<PathBuf> = std::fs::read_dir(exts)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("ms-dotnettools.csharp-"))
            })
            .collect();
        csharp.sort();
        csharp
            .into_iter()
            .rev()
            .map(|e| e.join(".roslyn/Microsoft.CodeAnalysis.LanguageServer.dll"))
            .find(|p| p.is_file())
    })
}

/// `dotnet`: on PATH (or Homebrew's), else where Microsoft's installers
/// and `dotnet-install` put it.
pub fn dotnet() -> PathBuf {
    oxide_workbench::agents::find_program("dotnet")
        .or_else(|| {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            [
                Some(PathBuf::from("/usr/local/share/dotnet/dotnet")),
                home.map(|h| h.join(".dotnet/dotnet")),
            ]
            .into_iter()
            .flatten()
            .find(|p| p.is_file())
        })
        .unwrap_or_else(|| "dotnet".into())
}

/// netcoredbg: on PATH, else where its release is unpacked
/// (`~/.local/share/netcoredbg`, `~/.netcoredbg`); its name otherwise, for
/// the "can't find the debugger" notice.
fn netcoredbg() -> String {
    if let Some(p) = oxide_workbench::agents::find_program("netcoredbg") {
        return p.to_string_lossy().into_owned();
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    home.into_iter()
        .flat_map(|h| {
            [
                h.join(".local/share/netcoredbg/netcoredbg"),
                h.join(".netcoredbg/netcoredbg"),
            ]
        })
        .find(|p| p.is_file())
        .map_or_else(|| "netcoredbg".into(), |p| p.to_string_lossy().into_owned())
}

/// Roslyn's server through `dotnet`, with its logs in the temporary
/// folder; `None` when it isn't installed (the install hint is said).
fn launch(_root: &Path) -> Option<(String, Vec<String>)> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    let dll = server_dll(&home)?;
    let logs = std::env::temp_dir().join("oxide-roslyn-logs");
    Some((
        dotnet().to_string_lossy().into_owned(),
        vec![
            dll.to_string_lossy().into_owned(),
            "--stdio".into(),
            "--logLevel".into(),
            "Warning".into(),
            "--extensionLogDirectory".into(),
            logs.to_string_lossy().into_owned(),
        ],
    ))
}

pub struct CSharp;

impl Language for CSharp {
    fn profiles(&self) -> Vec<Box<dyn oxide_workbench::profile::LanguageProfile>> {
        vec![Box::new(tooling::dotnet::DotnetProfile)]
    }

    fn id(&self) -> &'static str {
        "csharp"
    }

    fn name(&self) -> &'static str {
        "C#"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // How statements end, for Complete Current Statement (D-587).
            statements: vec![oxide_workbench::language::StatementsContribution {
                extensions: EXTENSIONS.to_vec(),
                end: Some(';'),
                blocks: vec![
                    "if",
                    "else",
                    "while",
                    "for",
                    "foreach",
                    "do",
                    "switch",
                    "try",
                    "class",
                    "interface",
                    "struct",
                    "enum",
                    "namespace",
                ],
            }],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                EXTENSIONS.to_vec(),
                &['"', '\''],
            )],
            // OxIDE's own ⌥Enter intentions, Surround With, Unwrap (D-511).
            intentions: intentions(),
            intention_catalogue: intention_catalogue(),
            // The gutter's implements / implemented markers (D-494): up by
            // the base list's definitions, down by implementations.
            hierarchy: vec![hierarchy()],
            grammars: vec![GrammarContribution {
                names: vec!["csharp", "c#", "cs"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            // File-based apps run as scripts (`#!/usr/bin/env dotnet`).
            file_types: vec![FileTypeContribution {
                extension: "cs",
                names: Vec::new(),
                interpreters: vec!["dotnet"],
            }],
            language_servers: vec![LanguageServer {
                language_id: "csharp",
                extensions: EXTENSIONS.to_vec(),
                command: "roslyn-language-server".into(),
                args: vec!["--stdio"],
                npx_package: None,
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: Some(launch),
                init_for: None,
                install_hint: Some(INSTALL),
                on_start: Some(open_at),
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                init_options: None,
                settings: serde_json::Value::Null,
                reports_status: false,
                root_for: dotnet_root,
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
                extensions: EXTENSIONS.to_vec(),
                line: Some("//"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: EXTENSIONS.to_vec(),
                icon: icon(),
            }],
            runnables: vec![RunnablesContribution {
                language: "csharp",
                extensions: EXTENSIONS.to_vec(),
                find: Arc::new(runnables::find),
            }],
            config_types: vec![run::config_type(Some(icon()))],
            // netcoredbg (D-458), Samsung's MIT debugger, over standard
            // input and output in VS Code's protocol.
            debug_adapters: vec![DebugAdapter {
                force_step_into: None,
                jump: None,
                continue_threads: None,
                tune: None,
                language: "csharp",
                extensions: EXTENSIONS.to_vec(),
                adapter_id: "coreclr",
                command: |_| netcoredbg(),
                args: vec!["--interpreter=vscode"],
                transport: DebugTransport::Stdio,
                exception_filters: Vec::new(),
                launch: |_| serde_json::json!({ "justMyCode": true }),
                console: None,
                attach: Some(oxide_workbench::language::DebugAttach {
                    // netcoredbg attaches to a running .NET process.
                    label: ".NET",
                    accepts: |p| {
                        let n = p.name.to_lowercase();
                        n == "dotnet" || n == "dotnet.exe"
                    },
                    args: |p| serde_json::json!({ "request": "attach", "processId": p.pid }),
                    wait_for: None,
                }),
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("C#", tree_sitter_c_sharp::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(&[
                "namespace_declaration",
                "class_declaration",
                "struct_declaration",
                "interface_declaration",
                "record_declaration",
                "enum_declaration",
                "method_declaration",
                "constructor_declaration",
                "property_declaration",
                "local_function_statement",
            ])
            .with_folds(
                &["switch_body", "initializer_expression", "accessor_list"],
                &["comment", "using_directive"],
            )
            // A file-scoped namespace isn't one: its types are its siblings in the
            // tree (and Rider's structure starts at the types).
            .with_symbols(&[
                ("namespace_declaration", ""),
                ("class_declaration", ""),
                ("struct_declaration", ""),
                ("interface_declaration", ""),
                ("record_declaration", ""),
                ("enum_declaration", ""),
                ("delegate_declaration", ""),
                ("method_declaration", "()"),
                ("constructor_declaration", "()"),
                ("property_declaration", ""),
                ("event_declaration", ""),
                ("enum_member_declaration", ""),
            ]),
    )
}

#[cfg(test)]
mod tests;

/// C#'s hierarchy finder (D-494).
fn hierarchy() -> oxide_workbench::language::HierarchyContribution {
    oxide_workbench::language::HierarchyContribution::from_query(
        EXTENSIONS.to_vec(),
        tree_sitter_c_sharp::LANGUAGE.into(),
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

    const fn member(provided: bool, what: &'static str) -> HierarchyKind {
        Member { provided, what }
    }
    const fn up(certain: bool, what: &'static str) -> HierarchyKind {
        Implementing { what, certain }
    }

    #[test]
    fn interfaces_classes_and_their_members() {
        let src = "\
namespace N;
public interface IShape : INamed, IComparable<IShape> {
    double Area();
    string Name => \"x\";
    double Side { get; }
    void Describe() {}
}
public abstract class Base : Ns.IShape {
    public abstract double Area();
    public virtual string Describe() => \"\";
    public override string ToString() => \"\";
    public double Side { get; }
    static void Helper() {}
}
public record Square(double S) : Base;
class Plain {
    void F() {}
}
";
        let s = |x: &str| x.to_string();
        let shape = vec![s("INamed"), s("IComparable")];
        let base = vec![s("IShape")];
        assert_eq!(
            found(src),
            vec![
                (1, s("IShape"), Interface, shape.clone()),
                (2, s("Area"), member(false, "method"), shape.clone()),
                (3, s("Name"), member(false, "property"), shape.clone()),
                (4, s("Side"), member(false, "property"), shape.clone()),
                (5, s("Describe"), member(true, "method"), shape.clone()),
                (7, s("Base"), Type, base.clone()),
                (8, s("Area"), up(false, "method"), base.clone()),
                (8, s("Area"), member(false, "method"), base.clone()),
                (9, s("Describe"), up(false, "method"), base.clone()),
                (9, s("Describe"), member(true, "method"), base.clone()),
                (10, s("ToString"), up(true, "method"), base.clone()),
                (11, s("Side"), up(false, "property"), base.clone()),
                (12, s("Helper"), up(false, "method"), base.clone()),
                (14, s("Square"), Type, vec![s("Base")]),
                (15, s("Plain"), Type, vec![]),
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
            title: "foreach",
            head: "foreach (var $0 in ) {",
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
            title: "using",
            head: "using ($0) {",
            tail: "}",
        },
        T {
            title: "lock",
            head: "lock ($0) {",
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
    let lang: oxide_syntax::tree_sitter::Language = tree_sitter_c_sharp::LANGUAGE.into();
    vec![I {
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
    fn csharp_intentions() {
        let src = "class C {\n    int F() {\n        i|f (a < b && !c) {\n            return 1;\n        } else {\n            return 2;\n        }\n    }\n}\n";
        assert_eq!(
            one("cs", "invert-if", src),
            "class C {\n    int F() {\n        if (a >= b || c) {\n            return 2;\n        } else {\n            return 1;\n        }\n    }\n}\n"
        );
        assert_eq!(
            one("cs", "if-to-ternary", src),
            "class C {\n    int F() {\n        return a < b && !c ? 1 : 2;\n    }\n}\n"
        );
        assert_eq!(
            one(
                "cs",
                "invert-ternary",
                "class C { int y = a > b |? a : b; }"
            ),
            "class C { int y = a <= b ? b : a; }"
        );
        assert_eq!(
            one("cs", "flip-binary", "class C { bool y = a <| b; }"),
            "class C { bool y = b > a; }"
        );
        let ids: Vec<_> = at("cs", "class C { void F() { x += a <| b ? 1 : 2; } }")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(
            !ids.contains(&"ternary-to-if"),
            "+= isn't an assignment of the value"
        );
        assert_eq!(
            one(
                "cs",
                "ternary-to-if",
                "class C {\n    void F() {\n        x = c |? 1 : 2;\n    }\n}\n"
            ),
            "class C {\n    void F() {\n        if (c) {\n            x = 1;\n        } else {\n            x = 2;\n        }\n    }\n}\n"
        );
        assert_eq!(
            unwrap(
                "cs",
                "class C { void F() {\n    using (r) {\n        g|();\n    }\n} }"
            )[0]
            .0,
            "Unwrap 'using...'"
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
