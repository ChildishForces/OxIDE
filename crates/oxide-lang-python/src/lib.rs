//! Python (D-401, PLAN.md §2.16 group 3): tree-sitter-python with a
//! curated query in PyCharm's colours, classes and functions folding and
//! as symbols, `#` comments, IntelliJ's icons, scripts by their `#!` line
//! (`python`, `python3`), `requirements*.txt` by name (its icon and
//! comments), and pyright as the language server (`pyright-langserver
//! --stdio`, else through npx): types, completion, go to, diagnostics.

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
/// What implements and overrides what (D-499).
const HIERARCHY: &str = include_str!("../queries/hierarchy.scm");
const EXTENSIONS: &[&str] = &["py", "pyi", "pyw"];

pub struct Python;

impl Language for Python {
    fn id(&self) -> &'static str {
        "python"
    }

    fn name(&self) -> &'static str {
        "Python"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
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
            language_servers: vec![LanguageServer {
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
                watch_files: false,
                download: None,
                env: Vec::new(),
                reports_status: false,
                root_for: repository_root,
                semantic_capture: standard_semantic_capture,
                consent: None,
            }],
            comments: vec![CommentContribution {
                extensions: vec!["py", "pyi", "pyw", "requirements"],
                line: Some("#"),
                block: None,
            }],
            file_icons: vec![
                FileIcon {
                    names: vec![],
                    extensions: EXTENSIONS.to_vec(),
                    icon: oxide_render::Icon::from_svg(include_bytes!("../icons/python.svg"))
                        .expect("bundled icon is valid SVG"),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["requirements"],
                    icon: oxide_render::Icon::from_svg(include_bytes!("../icons/requirements.svg"))
                        .expect("bundled icon is valid SVG"),
                },
            ],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("Python", tree_sitter_python::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(&["class_definition", "function_definition"])
            .with_folds(
                &[],
                &["comment", "import_statement", "import_from_statement"],
            )
            .with_symbols(&[("class_definition", ""), ("function_definition", "()")]),
    )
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
