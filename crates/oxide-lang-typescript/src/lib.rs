//! JavaScript, JSX, TypeScript and TSX (ADR 0006, D-370), one language
//! family in one crate: TypeScript's grammar and queries build on
//! JavaScript's, and one language server serves all four.
//!
//! - **Grammars:** tree-sitter-javascript (`.js`, `.mjs`, `.cjs`, `.jsx`:
//!   it parses JSX too) and tree-sitter-typescript's two (`.ts`, `.mts`,
//!   `.cts`; `.tsx`).
//! - **Highlighting:** upstream's queries, curated for OxIDE's
//!   first-match rule (`queries/`): JSX's patterns first where there's
//!   JSX, then TypeScript's where it's TypeScript, then JavaScript's,
//!   plain identifiers last.
//! - **Structure:** classes, interfaces, enums, type aliases, namespaces,
//!   functions, methods, fields and top-level variables are symbols (a
//!   variable in a function body isn't); their blocks fold and give
//!   sticky headers, as do objects, arrays, JSX elements, block comments
//!   and runs of imports; `/** */` comments render as documentation.
//! - **Language server:** `typescript-language-server --stdio`, from the
//!   project's `node_modules/.bin` or wherever it's installed. OxIDE
//!   doesn't install it (`npm i -g typescript-language-server
//!   typescript`); without it, editing works without code insight.

pub mod packages;
pub mod run;
mod runnables;
mod server;
pub mod templates;

use server::{native_server, project_program};

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions, LanguageServer,
    RunnablesContribution, SymbolIcons, repository_root, standard_semantic_capture,
};

const JAVASCRIPT: &str = include_str!("../queries/javascript.scm");
const JS_PARAMS: &str = include_str!("../queries/javascript-params.scm");
const JSX: &str = include_str!("../queries/jsx.scm");
const TYPESCRIPT: &str = include_str!("../queries/typescript.scm");
/// What implements and overrides what (D-492).
const TS_HIERARCHY: &str = include_str!("../queries/hierarchy-typescript.scm");
const JS_HIERARCHY: &str = include_str!("../queries/hierarchy-javascript.scm");

const JS_EXTENSIONS: &[&str] = &["js", "mjs", "cjs", "jsx"];
const TS_EXTENSIONS: &[&str] = &["ts", "mts", "cts"];
const TSX_EXTENSIONS: &[&str] = &["tsx"];

/// Blocks that give sticky headers and fold.
const SCOPES: &[&str] = &[
    "class_declaration",
    "class",
    "abstract_class_declaration",
    "interface_declaration",
    "enum_declaration",
    "internal_module",
    "function_declaration",
    "generator_function_declaration",
    "function_expression",
    "arrow_function",
    "method_definition",
    "if_statement",
    "for_statement",
    "for_in_statement",
    "while_statement",
    "do_statement",
    "switch_statement",
    "try_statement",
];

/// What else folds: objects, arrays, JSX, block comments; runs of
/// imports and line comments.
const FOLDS: &[&str] = &[
    "object",
    "array",
    "object_type",
    "jsx_element",
    "template_string",
    "comment",
];
const FOLD_RUNS: &[&str] = &["import_statement", "comment"];

/// Symbols (breadcrumbs, Structure) and their labels' suffixes.
const SYMBOLS: &[(&str, &str)] = &[
    ("class_declaration", ""),
    ("class", ""),
    ("abstract_class_declaration", ""),
    ("interface_declaration", ""),
    ("enum_declaration", ""),
    ("type_alias_declaration", ""),
    ("internal_module", ""),
    ("function_declaration", "()"),
    ("generator_function_declaration", "()"),
    ("function_signature", "()"),
    ("method_definition", "()"),
    ("method_signature", "()"),
    ("abstract_method_signature", "()"),
    ("public_field_definition", ""),
    ("field_definition", ""),
    ("property_signature", ""),
    ("variable_declarator", ""),
];

/// Where a variable is a local, not a symbol.
const LOCAL_SCOPES: &[&str] = &[
    "statement_block",
    "arrow_function",
    "for_statement",
    "for_in_statement",
];

/// A bundled file icon for `extensions` (our own SVGs: parsing can't fail
/// at run time).
fn file_icon(extensions: &[&'static str], svg: &[u8]) -> oxide_workbench::language::FileIcon {
    oxide_workbench::language::FileIcon {
        names: Vec::new(),
        extensions: extensions.to_vec(),
        icon: oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG"),
    }
}

pub struct TypeScript;

impl Language for TypeScript {
    fn id(&self) -> &'static str {
        "typescript"
    }

    fn name(&self) -> &'static str {
        "JavaScript and TypeScript"
    }

    fn contributions(&self) -> LanguageContributions {
        let all: Vec<&'static str> = JS_EXTENSIONS
            .iter()
            .chain(TS_EXTENSIONS)
            .chain(TSX_EXTENSIONS)
            .copied()
            .collect();
        LanguageContributions {
            // New ▸ in the project view (D-426).
            new_files: vec![
                oxide_workbench::language::NewFileType {
                    title: "JavaScript File",
                    extension: "js",
                },
                oxide_workbench::language::NewFileType {
                    title: "TypeScript File",
                    extension: "ts",
                },
                oxide_workbench::language::NewFileType {
                    title: "JSX File",
                    extension: "jsx",
                },
                oxide_workbench::language::NewFileType {
                    title: "TSX File",
                    extension: "tsx",
                },
            ],
            // TypeScript's, JSX's and TSX's own icons (D-460); plain
            // JavaScript keeps the platform's.
            file_icons: vec![
                file_icon(TS_EXTENSIONS, include_bytes!("../icons/typeScript.svg")),
                file_icon(TSX_EXTENSIONS, include_bytes!("../icons/tsx.svg")),
                file_icon(&["jsx"], include_bytes!("../icons/jsx.svg")),
            ],
            grammars: vec![
                GrammarContribution {
                    names: vec!["javascript", "js", "jsx"],
                    extensions: JS_EXTENSIONS.to_vec(),
                    make: std::sync::Arc::new(javascript),
                },
                GrammarContribution {
                    names: vec!["typescript", "ts"],
                    extensions: TS_EXTENSIONS.to_vec(),
                    make: std::sync::Arc::new(typescript),
                },
                GrammarContribution {
                    names: vec!["tsx"],
                    extensions: TSX_EXTENSIONS.to_vec(),
                    make: std::sync::Arc::new(tsx),
                },
            ],
            language_servers: vec![LanguageServer {
                language_id: "typescript",
                extensions: all.clone(),
                document_languages: vec![
                    ("tsx", "typescriptreact"),
                    ("js", "javascript"),
                    ("mjs", "javascript"),
                    ("cjs", "javascript"),
                    ("jsx", "javascriptreact"),
                ],
                home_dirs: vec![".volta/bin", ".bun/bin", ".npm-global/bin"],
                program_for: Some(project_program),
                launch_for: Some(native_server),
                init_for: None,
                install_hint: None,
                command: "typescript-language-server".into(),
                args: vec!["--stdio"],
                // Never installed by OxIDE (D-370): used where it is.
                npx_package: None,
                init_options: Some(serde_json::json!({})),
                settings: serde_json::json!({}),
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
            symbol_icons: ["JavaScript", "TypeScript", "TSX"]
                .into_iter()
                .map(|grammar| SymbolIcons {
                    grammar,
                    icon: symbol_icon,
                })
                .collect(),
            // The gutter's implements / implemented markers (D-492).
            hierarchy: hierarchy(),
            // Tests' ▶ (D-372): describe/it/test in test files.
            runnables: vec![RunnablesContribution {
                language: "typescript",
                extensions: all.clone(),
                find: std::sync::Arc::new(runnables::find),
            }],
            // Its run configuration templates (D-372): a file, a package
            // script, tests; on Node, Bun or Deno.
            config_types: vec![
                run::tests_type(None),
                run::script_type(None),
                run::file_type(None),
            ],
            comments: vec![CommentContribution {
                extensions: all,
                line: Some("//"),
                block: Some(("/*", "*/")),
            }],
            project_templates: templates::all(),
            // The package manager that fetches servers and agents (D-408).
            settings: vec![packages::setting()],
            server_config: vec![oxide_workbench::language::ServerConfig {
                language: "typescript",
                apply: packages::configure,
            }],
            fetcher: Some(packages::fetch),
            ..Default::default()
        }
    }
}

/// A grammar with the family's scopes, folds, symbols and doc comments.
fn family(grammar: oxide_syntax::Grammar) -> Result<oxide_syntax::Grammar, String> {
    Ok(grammar
        .with_scopes(SCOPES)
        .with_folds(FOLDS, FOLD_RUNS)
        .with_doc_block_comments(&[("/**", "*/")])
        .with_symbols(SYMBOLS)
        .with_locals(&["variable_declarator"], LOCAL_SCOPES))
}

/// JavaScript (with JSX): JSX's patterns, its parameters', then the rest.
/// The hierarchy finders: JavaScript's classes; TypeScript's and TSX's
/// classes and interfaces. Up by the supertypes' definitions (tsserver has
/// no "go to base"), down by implementations (the defaults).
fn hierarchy() -> Vec<oxide_workbench::language::HierarchyContribution> {
    use oxide_workbench::language::HierarchyContribution as H;
    [
        (
            JS_EXTENSIONS,
            tree_sitter_javascript::LANGUAGE,
            JS_HIERARCHY,
        ),
        (
            TS_EXTENSIONS,
            tree_sitter_typescript::LANGUAGE_TYPESCRIPT,
            TS_HIERARCHY,
        ),
        (
            TSX_EXTENSIONS,
            tree_sitter_typescript::LANGUAGE_TSX,
            TS_HIERARCHY,
        ),
    ]
    .into_iter()
    .map(|(exts, lang, query)| {
        H::from_query(exts.to_vec(), lang.into(), query).expect("bundled hierarchy query compiles")
    })
    .collect()
}

fn javascript() -> Result<oxide_syntax::Grammar, String> {
    family(oxide_syntax::Grammar::new(
        "JavaScript",
        tree_sitter_javascript::LANGUAGE.into(),
        &format!("{JSX}\n{JS_PARAMS}\n{JAVASCRIPT}"),
    )?)
}

/// TypeScript: its patterns, then JavaScript's (no JSX in `.ts`).
fn typescript() -> Result<oxide_syntax::Grammar, String> {
    family(oxide_syntax::Grammar::new(
        "TypeScript",
        tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into(),
        &format!("{TYPESCRIPT}\n{JAVASCRIPT}"),
    )?)
}

/// TSX: JSX's, TypeScript's, then JavaScript's.
fn tsx() -> Result<oxide_syntax::Grammar, String> {
    family(oxide_syntax::Grammar::new(
        "TSX",
        tree_sitter_typescript::LANGUAGE_TSX.into(),
        &format!("{JSX}\n{TYPESCRIPT}\n{JAVASCRIPT}"),
    )?)
}

/// IntelliJ's node icons for a symbol (see icons/README.md).
fn symbol_icon(kind: &str, _parent: Option<&str>) -> Option<oxide_render::Icon> {
    use std::sync::OnceLock;
    macro_rules! icon {
        ($file:literal) => {{
            static ICON: OnceLock<oxide_render::Icon> = OnceLock::new();
            ICON.get_or_init(|| {
                oxide_render::Icon::from_svg(include_bytes!(concat!("../icons/", $file)))
                    .expect("bundled icon is valid SVG")
            })
            .clone()
        }};
    }
    Some(match kind {
        "class_declaration" | "class" | "abstract_class_declaration" => icon!("class.svg"),
        "interface_declaration" | "type_alias_declaration" => icon!("interface.svg"),
        "enum_declaration" => icon!("enum.svg"),
        "method_definition" | "method_signature" | "abstract_method_signature" => {
            icon!("method.svg")
        }
        "function_declaration" | "generator_function_declaration" | "function_signature" => {
            icon!("function.svg")
        }
        "public_field_definition" | "field_definition" => icon!("field.svg"),
        "property_signature" => icon!("property.svg"),
        "variable_declarator" => icon!("variable.svg"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammars_and_queries_load() {
        for g in TypeScript.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    fn doc(make: fn() -> Result<oxide_syntax::Grammar, String>, text: &str) -> (Rope, SyntaxDoc) {
        let rope = Rope::from_str(text);
        let doc = SyntaxDoc::new(Arc::new(make().unwrap()), &Languages::default(), &rope);
        (rope, doc)
    }

    /// The capture of the first `word` on line `line` (0-based).
    fn capture(
        make: fn() -> Result<oxide_syntax::Grammar, String>,
        text: &str,
        line: usize,
        word: &str,
    ) -> Option<String> {
        let grammar = make().unwrap();
        let names: Vec<String> = grammar
            .capture_names()
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (rope, doc) = doc(make, text);
        let spans = doc.highlight_lines(&rope, line..line + 1);
        let at = text.lines().nth(line)?.find(word)?;
        spans[0]
            .iter()
            .find(|s| s.bytes.contains(&at))
            .map(|s| names[s.capture as usize].clone())
    }

    const TS: &str = "import { a } from \"./a\";\n\
        export interface Shape {\n  area(): number;\n}\n\
        export class Circle implements Shape {\n  private r = 1;\n  area(): number {\n    const k = Math.PI;\n    return k * this.r;\n  }\n}\n\
        export function make(radius: number): Circle {\n  return new Circle();\n}\n\
        const MAX_SIZE = 10;\n";

    /// Definitions, calls, types, parameters, keywords and constants get
    /// their own colours, not the plain identifier's (the first pattern
    /// wins: the generic one is last).
    #[test]
    fn typescript_is_coloured_by_role() {
        assert_eq!(
            capture(typescript, TS, 1, "interface").as_deref(),
            Some("keyword")
        );
        assert_eq!(capture(typescript, TS, 1, "Shape").as_deref(), Some("type"));
        assert_eq!(
            capture(typescript, TS, 4, "Circle").as_deref(),
            Some("type")
        );
        assert_eq!(
            capture(typescript, TS, 6, "area").as_deref(),
            Some("function.method")
        );
        assert_eq!(
            capture(typescript, TS, 6, "number").as_deref(),
            Some("type.builtin")
        );
        assert_eq!(
            capture(typescript, TS, 11, "make").as_deref(),
            Some("function")
        );
        assert_eq!(
            capture(typescript, TS, 11, "radius").as_deref(),
            Some("variable.parameter")
        );
        assert_eq!(
            capture(typescript, TS, 12, "new").as_deref(),
            Some("keyword")
        );
        assert_eq!(
            capture(typescript, TS, 14, "MAX_SIZE").as_deref(),
            Some("constant")
        );
        assert_eq!(
            capture(typescript, TS, 0, "\"./a\"").as_deref(),
            Some("string")
        );
    }

    /// Structure: the file's declarations, nested; a variable in a
    /// method body isn't one.
    #[test]
    fn declarations_are_symbols_and_locals_are_not() {
        let (rope, doc) = doc(typescript, TS);
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(top, ["Shape", "Circle", "make()", "MAX_SIZE"]);
        let at = TS.find("Math.PI").unwrap();
        let path: Vec<String> = doc
            .symbols_at(&rope, at)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(path, ["Circle", "area()"], "no `k`: a local");
    }

    /// JSX: elements are tags, components types, attributes attributes,
    /// in JavaScript and in TSX.
    #[test]
    fn jsx_is_coloured_in_js_and_tsx() {
        let text =
            "function App() {\n  return <div className=\"x\"><Button onClick={go} /></div>;\n}\n";
        for make in [javascript as fn() -> _, tsx] {
            assert_eq!(capture(make, text, 1, "div").as_deref(), Some("tag"));
            assert_eq!(
                capture(make, text, 1, "className").as_deref(),
                Some("attribute")
            );
            assert_eq!(capture(make, text, 1, "Button").as_deref(), Some("type"));
            assert_eq!(capture(make, text, 0, "App").as_deref(), Some("function"));
        }
    }
}

#[cfg(test)]
mod hierarchy_tests {
    use oxide_workbench::language::HierarchyKind::{self, *};

    /// (line, name, parent, kind, supertypes' names) of what `ext`'s finder
    /// finds in `src`.
    fn found(ext: &str, src: &str) -> Vec<(usize, String, String, HierarchyKind, Vec<String>)> {
        let h = super::hierarchy();
        let f = h.iter().find(|h| h.extensions.contains(&ext)).unwrap();
        (f.find)(src)
            .into_iter()
            .map(|i| {
                let supers = i.supers.iter().map(|s| s.name.clone()).collect();
                (i.line, i.name, i.parent, i.kind, supers)
            })
            .collect()
    }

    const CANDIDATE: HierarchyKind = Implementing {
        what: "method",
        certain: false,
    };
    const OVERRIDABLE: HierarchyKind = Member {
        provided: true,
        what: "method",
    };

    #[test]
    fn typescript_classes_and_interfaces() {
        let src = "\
interface Shape extends Named<string> {
  area(): number;
  label: string;
}
abstract class Base implements Shape {
  abstract area(): number;
  describe() { return '' }
}
export class Square extends ns.Base {
  constructor() { super() }
  override describe() { return 'sq' }
  area() { return 1 }
}
";
        let s = |x: &str| x.to_string();
        for ext in ["ts", "tsx"] {
            assert_eq!(
                found(ext, src),
                vec![
                    (0, s("Shape"), s(""), Interface, vec![s("Named")]),
                    (
                        1,
                        s("area"),
                        s("Shape"),
                        Member {
                            provided: false,
                            what: "method"
                        },
                        vec![s("Named")]
                    ),
                    (
                        2,
                        s("label"),
                        s("Shape"),
                        Member {
                            provided: false,
                            what: "property"
                        },
                        vec![s("Named")]
                    ),
                    (4, s("Base"), s(""), Type, vec![s("Shape")]),
                    (5, s("area"), s("Shape"), CANDIDATE, vec![s("Shape")]),
                    (
                        5,
                        s("area"),
                        s("Base"),
                        Member {
                            provided: false,
                            what: "method"
                        },
                        vec![s("Shape")]
                    ),
                    (6, s("describe"), s("Shape"), CANDIDATE, vec![s("Shape")]),
                    (6, s("describe"), s("Base"), OVERRIDABLE, vec![s("Shape")]),
                    (8, s("Square"), s(""), Type, vec![s("Base")]),
                    (
                        10,
                        s("describe"),
                        s("Base"),
                        Implementing {
                            what: "method",
                            certain: true
                        },
                        vec![s("Base")]
                    ),
                    // An override may be overridden in turn.
                    (10, s("describe"), s("Square"), OVERRIDABLE, vec![s("Base")]),
                    (11, s("area"), s("Base"), CANDIDATE, vec![s("Base")]),
                    (11, s("area"), s("Square"), OVERRIDABLE, vec![s("Base")]),
                ],
                "{ext}"
            );
        }
    }

    #[test]
    fn javascript_classes() {
        let src = "class A {\n  f() {}\n  #p() {}\n}\nclass B extends lib.A {\n  constructor() { super() }\n  f() {}\n}\nclass C extends mixin(A) {}\n";
        let s = |x: &str| x.to_string();
        let none: Vec<String> = Vec::new();
        assert_eq!(
            found("js", src),
            vec![
                (0, s("A"), s(""), Type, none.clone()),
                (1, s("f"), s("A"), OVERRIDABLE, none.clone()),
                (4, s("B"), s(""), Type, vec![s("A")]),
                (6, s("f"), s("A"), CANDIDATE, vec![s("A")]),
                (6, s("f"), s("B"), OVERRIDABLE, vec![s("A")]),
                (8, s("C"), s(""), Type, none),
            ]
        );
    }
}
