//! Python (D-401): tree-sitter-python with a
//! curated query in PyCharm's colours, classes and functions folding and
//! as symbols, `#` comments, IntelliJ's icons, scripts by their `#!` line
//! (`python`, `python3`), `requirements*.txt` by name (its icon and
//! comments), and pyright as the language server (`pyright-langserver
//! --stdio`, else through npx): types, completion, go to, diagnostics.
//! Ruff's server (`ruff server`) serves beside it where it's installed
//! (D-519): its lint problems and their fixes, and Reformat Code.

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod tooling;

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, Companion, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
/// `re`'s patterns as regular expressions (D-531).
const INJECTIONS: &str = include_str!("../queries/injections.scm");
/// What implements and overrides what (D-499).
const HIERARCHY: &str = include_str!("../queries/hierarchy.scm");
/// The shapes OxIDE's own intentions work on (D-510).
const INTENTIONS: &str = include_str!("../queries/intentions.scm");

pub mod imports;
pub mod intentions;
mod rewrites;
pub mod run;
mod runnables;

/// Python's icon.
fn icon() -> oxide_render::Icon {
    oxide_render::Icon::from_svg(include_bytes!("../icons/python.svg"))
        .expect("bundled icon is valid SVG")
}
const EXTENSIONS: &[&str] = &["py", "pyi", "pyw"];

pub struct Python;

impl Language for Python {
    fn profiles(&self) -> Vec<Box<dyn oxide_workbench::profile::LanguageProfile>> {
        vec![Box::new(tooling::python::PythonProfile)]
    }

    fn id(&self) -> &'static str {
        "python"
    }

    fn name(&self) -> &'static str {
        "Python"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                EXTENSIONS.to_vec(),
                &['"', '\''],
            )],
            // OxIDE's own ⌥Enter intentions, Surround With, Unwrap and add
            // import (pyright offers none, D-504, D-510).
            intentions: vec![intentions()],
            intention_catalogue: intention_catalogue(),
            // The gutter's implements / implemented markers (D-499).
            hierarchy: vec![hierarchy()],
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "Python File",
                extension: "py",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["python", "py", "python3"],
                extensions: EXTENSIONS.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![
                FileTypeContribution {
                    extension: "py",
                    names: vec!["SConstruct", "SConscript"],
                    interpreters: vec!["python", "pypy", "uv"],
                },
                FileTypeContribution {
                    extension: "requirements",
                    names: vec!["requirements*.txt", "constraints.txt"],
                    interpreters: Vec::new(),
                },
            ],
            language_servers: vec![
                LanguageServer {
                    language_id: "python",
                    extensions: EXTENSIONS.to_vec(),
                    command: "pyright-langserver".into(),
                    args: vec!["--stdio"],
                    npx_package: Some("pyright"),
                    document_languages: Vec::new(),
                    home_dirs: Vec::new(),
                    program_for: None,
                    launch_for: None,
                    init_for: None,
                    install_hint: None,
                    init_options: None,
                    settings: serde_json::json!({ "python": { "analysis": { "autoSearchPaths": true, "useLibraryCodeForTypes": true, "diagnosticMode": "openFilesOnly" } } }),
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
                    // The project's interpreter, so pyright finds its packages (D-523).
                    settings_for: Some(pyright_settings),
                    icon: None,
                    completion_detail: None,
                    library_symbols: None,
                    wanted: None,
                },
                LanguageServer {
                    // Ruff beside pyright (D-519): lint problems with their
                    // fixes, Fix all, Organize imports, and formatting (pyright
                    // has none). The project's own first (its virtual
                    // environment), else where `uv tool` and pipx put it, else
                    // PATH; never fetched.
                    language_id: "python",
                    extensions: EXTENSIONS.to_vec(),
                    command: "ruff".into(),
                    args: vec!["server"],
                    npx_package: None,
                    document_languages: Vec::new(),
                    home_dirs: vec![".local/bin", ".cargo/bin"],
                    program_for: Some(venv_program),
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
                    companion: Some(Companion::plain(true)),
                    settings_for: None,
                    icon: None,
                    completion_detail: None,
                    library_symbols: None,
                    wanted: None,
                },
            ],
            comments: vec![CommentContribution {
                extensions: vec!["py", "pyi", "pyw", "requirements"],
                line: Some("#"),
                block: None,
                line_wrap: None,
            }],
            file_icons: vec![
                FileIcon {
                    names: vec![],
                    extensions: EXTENSIONS.to_vec(),
                    icon: icon(),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["requirements"],
                    icon: oxide_render::Icon::from_svg(include_bytes!("../icons/requirements.svg"))
                        .expect("bundled icon is valid SVG"),
                },
            ],
            // The ▶ (D-521): `__main__` checks, and tests in test files.
            runnables: vec![oxide_workbench::language::RunnablesContribution {
                language: "python",
                extensions: vec!["py"],
                find: Arc::new(runnables::find),
            }],
            // Its run configuration templates (D-521).
            config_types: vec![
                run::script_type(Some(icon())),
                run::tests_type(Some(icon())),
            ],
            // debugpy (D-522), from the project's environment: each plan
            // names its interpreter (`DebugPlan::adapter`).
            debug_adapters: vec![oxide_workbench::language::DebugAdapter {
                force_step_into: None,
                jump: None,
                continue_threads: None,
                tune: None,
                language: "python",
                extensions: vec!["py"],
                adapter_id: "debugpy",
                command: |_| if cfg!(windows) { "python" } else { "python3" }.into(),
                args: vec!["-m", "debugpy.adapter"],
                transport: oxide_workbench::language::DebugTransport::Stdio,
                exception_filters: vec![
                    oxide_workbench::language::ExceptionFilter {
                        id: "uncaught",
                        label: "Python: uncaught exceptions",
                        default: true,
                        function: None,
                        setting: None,
                    },
                    oxide_workbench::language::ExceptionFilter {
                        id: "raised",
                        label: "Python: raised exceptions",
                        default: false,
                        function: None,
                        setting: None,
                    },
                ],
                launch: |_| serde_json::json!({}),
                console: Some(oxide_workbench::language::DebugConsole {
                    title: "Debug Console",
                    prompt: ">>> ",
                }),
                attach: Some(oxide_workbench::language::DebugAttach {
                    // debugpy injects itself into a running Python.
                    label: "Python",
                    accepts: |p| p.name.to_lowercase().starts_with("python"),
                    args: |p| serde_json::json!({ "request": "attach", "processId": p.pid }),
                    wait_for: None,
                }),
            }],
            // uv (D-575): installs Python tools such as esbonio (and the
            // Python they run on) into OxIDE's folder.
            components: vec![oxide_workbench::components::Component {
                id: "uv",
                name: "uv",
                description: "Python's package and tool installer",
                language: "Python",
                command: "uv",
                source: oxide_workbench::components::Source::GitHub {
                    repo: "astral-sh/uv",
                    assets: vec![
                        oxide_workbench::components::Asset {
                            os: "macos",
                            arch: "aarch64",
                            name: "uv-aarch64-apple-darwin.tar.gz",
                            bin: "uv-aarch64-apple-darwin/uv",
                        },
                        oxide_workbench::components::Asset {
                            os: "macos",
                            arch: "x86_64",
                            name: "uv-x86_64-apple-darwin.tar.gz",
                            bin: "uv-x86_64-apple-darwin/uv",
                        },
                        oxide_workbench::components::Asset {
                            os: "linux",
                            arch: "x86_64",
                            name: "uv-x86_64-unknown-linux-gnu.tar.gz",
                            bin: "uv-x86_64-unknown-linux-gnu/uv",
                        },
                        oxide_workbench::components::Asset {
                            os: "linux",
                            arch: "aarch64",
                            name: "uv-aarch64-unknown-linux-gnu.tar.gz",
                            bin: "uv-aarch64-unknown-linux-gnu/uv",
                        },
                        oxide_workbench::components::Asset {
                            os: "windows",
                            arch: "x86_64",
                            name: "uv-x86_64-pc-windows-msvc.zip",
                            bin: "uv.exe",
                        },
                        oxide_workbench::components::Asset {
                            os: "windows",
                            arch: "aarch64",
                            name: "uv-aarch64-pc-windows-msvc.zip",
                            bin: "uv.exe",
                        },
                    ],
                },
                home: "https://docs.astral.sh/uv/",
                kind: oxide_workbench::components::Kind::Tool,
                provides: vec!["uvx"],
                search: vec!["~/.local/bin", "~/.cargo/bin"],
                ..Default::default()
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new("Python", tree_sitter_python::LANGUAGE.into(), HIGHLIGHTS)?
        .with_scopes(&["class_definition", "function_definition"])
        .with_folds(
            &[],
            &["comment", "import_statement", "import_from_statement"],
        )
        .with_symbols(&[("class_definition", ""), ("function_definition", "()")])
        .with_injections(INJECTIONS)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Python.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    /// Classes and their methods are symbols.
    #[test]
    fn classes_and_functions_are_symbols() {
        let text = "class Greeter:\n    def greet(self, name):\n        return name\n\ndef main():\n    pass\n";
        let rope = Rope::from_str(text);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(top, ["Greeter", "main()"]);
    }

    fn spans(src: &str, row: usize) -> Vec<(String, String)> {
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

    /// What the curated query colours (first-match).
    #[test]
    fn highlights() {
        let src = "class User:\n    def greet(self, n: int) -> str:\n        return self.name\n";
        let all: Vec<_> = (0..3).flat_map(|r| spans(src, r)).collect();
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("User"), Some("type"), "{all:?}");
        assert_eq!(cap("greet"), Some("function"), "{all:?}");
        assert_eq!(cap("self"), Some("keyword"), "{all:?}");
        assert_eq!(cap("int"), Some("type"), "{all:?}");
    }
}

/// Python's hierarchy finder (D-499): up by the bases' definitions and a
/// method by name; down by references kept where they're a base or an
/// overriding method (pyright has no implementation request).
fn hierarchy() -> oxide_workbench::language::HierarchyContribution {
    oxide_workbench::language::HierarchyContribution::from_query(
        EXTENSIONS.to_vec(),
        tree_sitter_python::LANGUAGE.into(),
        HIERARCHY,
    )
    .expect("the bundled hierarchy query compiles")
    .down(oxide_workbench::language::DownStrategy::References)
}

#[cfg(test)]
mod hierarchy_tests {
    use oxide_workbench::language::HierarchyKind::{self, *};

    #[test]
    fn protocols_classes_and_methods() {
        let src = "\
class Shape(Protocol):
    def area(self) -> float: ...

class Base(abc.ABC, Generic[T], metaclass=Meta):
    @abstractmethod
    def area(self): ...
    @typing.override
    def describe(self):
        def helper(): pass
        return ''
    def plain(self): pass

class Lone:
    def f(self): pass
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
        let bases = vec![s("ABC"), s("Generic")];
        let candidate = Implementing {
            what: "method",
            certain: false,
        };
        let overridable = Member {
            provided: true,
            what: "method",
        };
        assert_eq!(
            found,
            vec![
                (0, s("Shape"), Interface, vec![s("Protocol")]),
                (
                    1,
                    s("area"),
                    Member {
                        provided: false,
                        what: "method"
                    },
                    vec![s("Protocol")]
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
                (
                    7,
                    s("describe"),
                    Implementing {
                        what: "method",
                        certain: true
                    },
                    bases.clone()
                ),
                (7, s("describe"), overridable, bases.clone()),
                (10, s("plain"), candidate, bases.clone()),
                (10, s("plain"), overridable, bases.clone()),
                (12, s("Lone"), Type, vec![]),
                (13, s("f"), overridable, vec![]),
            ]
        );
    }
}

/// How Python writes what the intentions engine writes.
pub const INTENTION_SYNTAX: oxide_workbench::language::IntentionSyntax =
    oxide_workbench::language::IntentionSyntax {
        not: "not ",
        and: &["and"],
        or: &["or"],
        write_and: "and",
        write_or: "or",
        negated: &[
            ("<", ">="),
            (">", "<="),
            ("==", "!="),
            ("in", "not in"),
            ("is", "is not"),
        ],
        flipped: &[("<", ">"), ("<=", ">="), ("==", "=="), ("!=", "!=")],
        true_: "True",
        false_: "False",
        if_else: "if $c:\n$i$u$t\n$ielse:\n$i$u$e",
        return_stmt: "return $x",
        assign_stmt: "$v = $x",
        ternary: Some("$a if $c else $b"),
    };

/// Surround With's templates (⌥⌘T, D-510), PyCharm's.
const SURROUND: &[oxide_workbench::language::SurroundTemplate] = {
    use oxide_workbench::language::SurroundTemplate as T;
    &[
        T {
            title: "if",
            head: "if $0:",
            tail: "",
        },
        T {
            title: "if / else",
            head: "if $0:",
            tail: "else:\n    pass",
        },
        T {
            title: "while",
            head: "while $0:",
            tail: "",
        },
        T {
            title: "for",
            head: "for $0 in :",
            tail: "",
        },
        T {
            title: "try / except",
            head: "try:",
            tail: "except $0Exception:\n    pass",
        },
        T {
            title: "try / finally",
            head: "try:",
            tail: "finally:\n    $0pass",
        },
        T {
            title: "with",
            head: "with $0:",
            tail: "",
        },
    ]
};

/// pyright's settings for a project: its virtual environment's
/// interpreter (D-523), as VS Code tells it the selected one. Without it,
/// pyright uses the first `python` on PATH and can't find the packages the
/// project installed.
fn pyright_settings(root: &std::path::Path) -> Option<serde_json::Value> {
    let python = run::project_interpreter().or_else(|| run::venv_python(root))?;
    Some(serde_json::json!({ "python": { "pythonPath": python.to_string_lossy() } }))
}

/// `command` from the project's virtual environment (`.venv`, `venv` or
/// `env`, at the root or a folder above it); `None`: looked for as usual.
fn venv_program(command: &str, root: &std::path::Path) -> Option<String> {
    let (bin, exe) = if cfg!(windows) {
        ("Scripts", format!("{command}.exe"))
    } else {
        ("bin", command.to_string())
    };
    root.ancestors()
        .flat_map(|d| [".venv", "venv", "env"].map(|v| d.join(v).join(bin).join(&exe)))
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

/// Python's own intentions (D-510).
fn intentions() -> oxide_workbench::language::IntentionContribution {
    let lang: oxide_syntax::tree_sitter::Language = tree_sitter_python::LANGUAGE.into();
    oxide_workbench::language::IntentionContribution {
        extensions: EXTENSIONS.to_vec(),
        find: {
            let shared = oxide_workbench::intentions_query::finder(
                lang.clone(),
                INTENTIONS,
                INTENTION_SYNTAX,
            )
            .expect("bundled intentions query compiles");
            let lang = lang.clone();
            std::sync::Arc::new(move |text: &str, at: std::ops::Range<usize>| {
                let mut out = shared(text, at.clone());
                out.extend(intentions::find(&lang, text, at));
                out
            })
        },
        hide_kinds: Vec::new(),
        surround: SURROUND.to_vec(),
        unwrap: Some(
            oxide_workbench::intentions_query::unwrapper(lang, INTENTIONS)
                .expect("bundled intentions query compiles"),
        ),
        find_at: Some(std::sync::Arc::new(imports::find)),
        hide_titles: Vec::new(),
    }
}

#[cfg(test)]
mod intention_tests {
    use oxide_workbench::intentions_query::{apply, surround};

    fn at(src: &str) -> Vec<(&'static str, String)> {
        let i = src.find('|').unwrap();
        let text = src.replacen('|', "", 1);
        (super::intentions().find)(&text, i..i)
            .into_iter()
            .map(|x| (x.id, apply(&text, &x.edits)))
            .collect()
    }

    fn one(id: &str, src: &str) -> String {
        let found = at(src);
        found
            .iter()
            .find(|(i, _)| *i == id)
            .unwrap_or_else(|| panic!("no {id} in {found:?}"))
            .1
            .clone()
    }

    #[test]
    fn ifs_invert_merge_and_become_ternaries() {
        assert_eq!(
            one(
                "invert-if",
                "def f(a, b):\n    i|f a < b and not b:\n        return 1\n    else:\n        return 2\n"
            ),
            "def f(a, b):\n    if a >= b or b:\n        return 2\n    else:\n        return 1\n"
        );
        let ids: Vec<_> = at("i|f a:\n    x()\nelif b:\n    y()\nelse:\n    z()\n")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(!ids.contains(&"invert-if"), "elif");
        assert_eq!(
            one(
                "merge-ifs",
                "i|f a or b:\n    if c:\n        go()\n        more()\n"
            ),
            "if (a or b) and c:\n    go()\n    more()\n"
        );
        assert_eq!(
            one(
                "if-to-ternary",
                "def f():\n    i|f a:\n        return 1\n    else:\n        return 2\n"
            ),
            "def f():\n    return 1 if a else 2\n"
        );
    }

    #[test]
    fn conditionals_comparisons_and_not() {
        assert_eq!(
            one("invert-ternary", "y = 1 if a |> b else 2"),
            "y = 2 if a <= b else 1"
        );
        assert_eq!(
            one("ternary-to-if", "def f():\n    return 1 if |a else 2\n"),
            "def f():\n    if a:\n        return 1\n    else:\n        return 2\n"
        );
        assert_eq!(one("flip-binary", "x = a <| b"), "x = b > a");
        assert_eq!(one("de-morgan", "x = a a|nd not b"), "x = not (not a or b)");
        assert_eq!(
            one("invert-if", "i|f x in y:\n    a()\nelse:\n    b()\n")
                .lines()
                .next()
                .unwrap(),
            "if x not in y:"
        );
        assert_eq!(
            one("invert-if", "i|f x is not None:\n    a()\nelse:\n    b()\n")
                .lines()
                .next()
                .unwrap(),
            "if x is None:"
        );
        let ids: Vec<_> = at("x = f() <| g()").into_iter().map(|x| x.0).collect();
        assert!(!ids.contains(&"flip-binary"), "calls keep their order");
    }

    #[test]
    fn f_strings_and_dicts() {
        assert_eq!(
            one("to-fstring", "s = 'x' + str(a) |+ 'y{'"),
            "s = f'x{a}y{{'"
        );
        assert_eq!(one("to-fstring", "s = n +| \" px\""), "s = f\"{n} px\"");
        assert!(
            !at("s = 1 + 2 |+ 'a'").iter().any(|x| x.0 == "to-fstring"),
            "a sum first"
        );
        assert!(
            !at("s = 'a' |+ d['k']").iter().any(|x| x.0 == "to-fstring"),
            "the quote inside"
        );
        assert_eq!(
            one("to-fstring", "s = '{} is {:.2f} ({n})'.for|mat(a, b, n=c)"),
            "s = f'{a} is {b:.2f} ({c})'"
        );
        assert_eq!(
            one("to-fstring", "s = '{1}{0}{{x}}'.for|mat(a, b)"),
            "s = f'{b}{a}{{x}}'"
        );
        assert!(
            !at("s = '{} {}'.for|mat(a)")
                .iter()
                .any(|x| x.0 == "to-fstring"),
            "too few"
        );
        assert_eq!(
            one("dict-literal-to-call", "d = {|'a': 1, \"b\": x}"),
            "d = dict(a=1, b=x)"
        );
        assert!(
            !at("d = {|'a b': 1}")
                .iter()
                .any(|x| x.0 == "dict-literal-to-call"),
            "not a name"
        );
        assert_eq!(
            one("dict-call-to-literal", "d = di|ct(a=1, b=x)"),
            "d = {\"a\": 1, \"b\": x}"
        );
        assert!(
            !at("d = di|ct(items)")
                .iter()
                .any(|x| x.0 == "dict-call-to-literal")
        );
    }

    #[test]
    fn surround_and_unwrap() {
        let c = super::intentions();
        let text = "def f():\n    go()\n";
        let found = surround(text, 16..16, &c.surround);
        let w = found.iter().find(|i| i.title == "with").unwrap();
        assert_eq!(
            apply(text, &w.edits),
            "def f():\n    with :\n        go()\n"
        );
        let t = found.iter().find(|i| i.title == "try / except").unwrap();
        assert_eq!(
            apply(text, &t.edits),
            "def f():\n    try:\n        go()\n    except Exception:\n        pass\n"
        );
        let unwrap = c.unwrap.as_ref().unwrap();
        let text = "for x in xs:\n    if x:\n        go(x)\n        more()\n";
        let at = text.find("go").unwrap();
        let found = unwrap(text, at..at);
        assert_eq!(found[0].title, "Unwrap 'if...'");
        assert_eq!(
            apply(text, &found[0].edits),
            "for x in xs:\n    go(x)\n    more()\n"
        );
    }

    fn none(id: &str, src: &str) -> bool {
        !at(src).iter().any(|x| x.0 == id)
    }

    #[test]
    fn functions_and_lambdas() {
        assert_eq!(
            one("def-to-lambda", "d|ef add(a, b=1, *r):\n    return a + b\n"),
            "add = lambda a, b=1, *r: a + b\n"
        );
        assert_eq!(
            one("def-to-lambda", "def |f():\n    return 1\n"),
            "f = lambda: 1\n"
        );
        assert!(none("def-to-lambda", "def |f(a: int):\n    return a\n"));
        assert!(none(
            "def-to-lambda",
            "def |f(a):\n    x = a\n    return x\n"
        ));
        assert!(none("def-to-lambda", "@cache\ndef |f(a):\n    return a\n"));
        assert_eq!(
            one(
                "lambda-to-def",
                "class C:\n    f| = lambda self, a: a * 2\n"
            ),
            "class C:\n    def f(self, a):\n        return a * 2\n"
        );
        assert_eq!(
            one("lambda-to-def", "g = lam|bda: 0\n"),
            "def g():\n    return 0\n"
        );
    }

    #[test]
    fn percent_formatting_becomes_f_strings() {
        assert_eq!(
            one("to-fstring", "s = '%s is %.2f%%' |% (a, b)"),
            "s = f'{a} is {b:.2f}%'"
        );
        assert_eq!(
            one("to-fstring", "s = \"%-5s,%05d,%r,%x {\" |% (n, i, o, h)"),
            "s = f\"{n:<5},{i:05d},{o!r},{h:x} {{\""
        );
        assert_eq!(one("to-fstring", "s = '%5s' |% name"), "s = f'{name:>5}'");
        assert!(none("to-fstring", "s = '%s %s' |% (a,)"), "too few");
        assert!(none("to-fstring", "s = '%(a)s' |% d"), "by name");
    }

    #[test]
    fn quotes() {
        assert_eq!(one("to-double-quotes", "s = 'it\\'s |x'"), "s = \"it's x\"");
        assert_eq!(one("to-single-quotes", "s = f\"{a}|b\""), "s = f'{a}b'");
        assert!(none("to-single-quotes", "s = \"it'|s\""));
        assert_eq!(one("to-triple-quotes", "s = r'a|\\d'"), "s = r'''a\\d'''");
        assert!(none("to-double-quotes", "s = '''a|'''"));
    }

    #[test]
    fn import_forms() {
        assert_eq!(
            one(
                "import-to-from",
                "import o|s.path\nos.path.join(a, os.path.sep)\nos.path.join(b)\n"
            ),
            "from os.path import join, sep\njoin(a, sep)\njoin(b)\n"
        );
        assert!(
            none("import-to-from", "import o|s\nos.path\nprint(os)\n"),
            "a bare use"
        );
        assert!(
            none("import-to-from", "import o|s\nos.path\npath = 1\n"),
            "the name is taken"
        );
        assert_eq!(
            one(
                "from-to-import",
                "from os.path import jo|in, sep\njoin(a, sep, sep=1)\nx.join\n"
            ),
            "import os.path\nos.path.join(a, os.path.sep, sep=1)\nx.join\n"
        );
        assert!(
            none(
                "from-to-import",
                "from os import pa|th\ndef f(path):\n    path\n"
            ),
            "a parameter of that name"
        );
        assert!(none("from-to-import", "from os import pa|th as p\np\n"));
    }

    #[test]
    fn docstring_stub() {
        let text = "class C:\n    def m(self, a, *rest, k=1):\n        return a\n";
        let found = (super::intentions().find)(text, 18..18);
        let i = found.iter().find(|i| i.id == "docstring-stub").unwrap();
        let after = apply(text, &i.edits);
        assert_eq!(
            after,
            "class C:\n    def m(self, a, *rest, k=1):\n        \"\"\"\n        \n        :param a: \n        :param rest: \n        :param k: \n        :return: \n        \"\"\"\n        return a\n"
        );
        let c = i.caret.unwrap();
        assert_eq!(&after[c - 12..c], "\"\"\"\n        ");
        assert!(none(
            "docstring-stub",
            "def |f():\n    \"\"\"Doc.\"\"\"\n    pass\n"
        ));
        assert!(none("docstring-stub", "def |f(): pass\n"));
    }

    #[test]
    fn redundant_parentheses() {
        assert_eq!(
            one("remove-parens", "if(|a and b):\n    pass\n"),
            "if a and b:\n    pass\n"
        );
        assert_eq!(one("remove-parens", "x = (|y + 1)"), "x = y + 1");
        assert_eq!(one("remove-parens", "x = f(((|y)))"), "x = f((y))");
        assert!(none("remove-parens", "x = (|y := 1)"));
        assert!(none("remove-parens", "x = (|a +\n     b)"));
        assert!(none("remove-parens", "x = (|a) * b"));
    }

    #[test]
    fn static_method_to_function() {
        let src = "class C:\n    def a(self):\n        return self.m(1)\n\n    @staticmethod\n    def |m(x):\n        if x:\n            return C.m(x - 1)\n        return 0\n\n\nC.m(2)\n";
        assert_eq!(
            one("static-to-function", src),
            "class C:\n    def a(self):\n        return m(1)\n\n\ndef m(x):\n    if x:\n        return m(x - 1)\n    return 0\n\n\nm(2)\n"
        );
        let src = "class C:\n    @staticmethod\n    def |m():\n        pass\n\n    x = 1\n\nprint(C.m())\n";
        assert_eq!(
            one("static-to-function", src),
            "class C:\n    x = 1\n\n\ndef m():\n    pass\n\nprint(m())\n"
        );
        assert!(none(
            "static-to-function",
            "class C:\n    @staticmethod\n    def |m():\n        pass\n\ndef m():\n    pass\n"
        ));
    }

    #[test]
    fn function_to_static_method() {
        let src = "class C:\n    x = 1\n\n\ndef h|elper(a):\n    return helper(a - 1) if a else 0\n\n\nprint(helper(2))\n";
        assert_eq!(
            one("function-to-static", src),
            "class C:\n    x = 1\n\n    @staticmethod\n    def helper(a):\n        return C.helper(a - 1) if a else 0\n\n\nprint(C.helper(2))\n"
        );
        assert!(
            none("function-to-static", "def h|elper():\n    pass\n"),
            "no class"
        );
    }

    #[test]
    fn create_from_usage() {
        let text = "import os\n\ndef main():\n    x = 1\n    hel|per(x, os.sep, k=2, *a)\n";
        assert_eq!(
            one("create-function", text),
            "import os\n\ndef helper(x, param, k, *args):\n    pass\n\n\ndef main():\n    x = 1\n    helper(x, os.sep, k=2, *a)\n"
        );
        assert_eq!(
            one("create-class", "p = Po|int(1, y)\n"),
            "class Point:\n    def __init__(self, param, y):\n        pass\n\n\np = Point(1, y)\n"
        );
        assert!(none(
            "create-function",
            "def helper():\n    pass\n\nhel|per()\n"
        ));
        assert!(none(
            "create-function",
            "from os import helper\nhel|per()\n"
        ));
        assert!(none("create-function", "from m import *\nhel|per()\n"));
        assert!(none("create-function", "pri|nt(1)\n"));
    }

    /// Ruff from the project's virtual environment (D-519), at the root or
    /// above it.
    #[test]
    fn ruff_from_the_virtual_environment() {
        let dir = std::env::temp_dir().join("oxide-python-venv");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("pkg/sub")).unwrap();
        assert_eq!(super::venv_program("ruff", &dir.join("pkg/sub")), None);
        let bin = dir
            .join(".venv")
            .join(if cfg!(windows) { "Scripts" } else { "bin" });
        std::fs::create_dir_all(&bin).unwrap();
        let exe = bin.join(if cfg!(windows) { "ruff.exe" } else { "ruff" });
        std::fs::write(&exe, "").unwrap();
        assert_eq!(
            super::venv_program("ruff", &dir.join("pkg/sub")),
            Some(exe.to_string_lossy().into_owned())
        );
        let servers =
            &<super::Python as oxide_workbench::language::Language>::contributions(&super::Python)
                .language_servers;
        assert_eq!(servers[0].command, "pyright-langserver");
        assert!(servers[0].companion.is_none());
        assert_eq!(servers[1].command, "ruff");
        assert!(servers[1].companion.is_some_and(|c| c.diagnostics));
    }

    /// pyright is told the project's interpreter (D-523), merged over the
    /// language's settings; nothing without a virtual environment.
    #[test]
    fn pyright_gets_the_projects_interpreter() {
        let dir = std::env::temp_dir().join("oxide-python-pyright");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let servers =
            &<super::Python as oxide_workbench::language::Language>::contributions(&super::Python)
                .language_servers;
        let at = |d: &std::path::Path| oxide_workbench::language::settings_at(&servers[0], d);
        assert!(at(&dir)["python"].get("pythonPath").is_none());
        let bin = dir
            .join(".venv")
            .join(if cfg!(windows) { "Scripts" } else { "bin" });
        std::fs::create_dir_all(&bin).unwrap();
        let py = bin.join(if cfg!(windows) {
            "python.exe"
        } else {
            "python"
        });
        std::fs::write(&py, "").unwrap();
        let s = at(&dir);
        assert_eq!(s["python"]["pythonPath"], py.to_string_lossy().as_ref());
        assert_eq!(
            s["python"]["analysis"]["diagnosticMode"], "openFilesOnly",
            "the language's own kept"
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
const OWN_INTENTIONS: &[(&str, &str, &str)] = &[
    (
        "to-fstring",
        "Convert to f-string",
        "A string formatted with '%' or str.format() becomes an f-string with the values in place.",
    ),
    (
        "to-triple-quotes",
        "Convert to triple-quoted string",
        "A string literal becomes a triple-quoted one, keeping its prefix and escapes.",
    ),
    (
        "dict-literal-to-call",
        "Convert dict literal to dict constructor",
        "A dict literal with string keys becomes a dict(...) call with keyword arguments.",
    ),
    (
        "dict-call-to-literal",
        "Convert dict constructor to dict literal",
        "A dict(...) call with keyword arguments becomes a dict literal.",
    ),
    (
        "def-to-lambda",
        "Convert function to lambda",
        "A function that only returns an expression becomes a lambda assigned to its name.",
    ),
    (
        "lambda-to-def",
        "Convert lambda to function",
        "A lambda assigned to a name becomes a function definition returning its expression.",
    ),
    (
        "import-to-from",
        "Convert 'import module' to 'from module import'",
        "An 'import module' statement becomes 'from module import' the names used, and their uses lose the module's prefix.",
    ),
    (
        "from-to-import",
        "Convert 'from module import' to 'import module'",
        "A 'from module import' statement becomes 'import module', and the names' uses gain the module's prefix.",
    ),
    (
        "docstring-stub",
        "Insert documentation string stub",
        "Adds a docstring to a function, with a line for each parameter and the return value.",
    ),
    (
        "remove-parens",
        "Remove redundant parentheses",
        "Removes parentheses that change nothing: around a condition, a return value or a whole expression.",
    ),
    (
        "static-to-function",
        "Convert static method to function",
        "A static method becomes a module-level function, and its calls follow.",
    ),
    (
        "function-to-static",
        "Move function to class as static method",
        "A module-level function becomes a static method of a class in the file, and its calls follow.",
    ),
    (
        "import",
        "Import a name",
        "A name that isn't imported: adds the import for the module that defines it, found in the project.",
    ),
];
