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

use std::path::{Path, PathBuf};

use oxide_workbench::language::{
    CommentContribution, GrammarContribution, Language, LanguageContributions, LanguageServer,
    SymbolIcons, repository_root, standard_semantic_capture,
};

const JAVASCRIPT: &str = include_str!("../queries/javascript.scm");
const JS_PARAMS: &str = include_str!("../queries/javascript-params.scm");
const JSX: &str = include_str!("../queries/jsx.scm");
const TYPESCRIPT: &str = include_str!("../queries/typescript.scm");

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
            grammars: vec![
                GrammarContribution {
                    names: vec!["javascript", "js", "jsx"],
                    extensions: JS_EXTENSIONS.to_vec(),
                    make: javascript,
                },
                GrammarContribution {
                    names: vec!["typescript", "ts"],
                    extensions: TS_EXTENSIONS.to_vec(),
                    make: typescript,
                },
                GrammarContribution {
                    names: vec!["tsx"],
                    extensions: TSX_EXTENSIONS.to_vec(),
                    make: tsx,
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
                command: "typescript-language-server".into(),
                args: vec!["--stdio"],
                // Never installed by OxIDE (D-370): used where it is.
                npx_package: None,
                init_options: Some(serde_json::json!({})),
                settings: serde_json::json!({}),
                reports_status: false,
                root_for: repository_root,
                semantic_capture: standard_semantic_capture,
            }],
            symbol_icons: ["JavaScript", "TypeScript", "TSX"]
                .into_iter()
                .map(|grammar| SymbolIcons {
                    grammar,
                    icon: symbol_icon,
                })
                .collect(),
            comments: vec![CommentContribution {
                extensions: all,
                line: Some("//"),
                block: Some(("/*", "*/")),
            }],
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

/// The project's own TypeScript as its server, when it's TypeScript 7 or
/// later (D-370): the native port has no `tsserver.js`, so
/// `typescript-language-server` can't drive it, but its `tsc` is a
/// language server itself (`tsc --lsp --stdio`). The nearest
/// `node_modules/typescript` above the root decides; `None` for an older
/// one, or none (then `typescript-language-server`). Reads files only.
fn native_server(root: &Path) -> Option<(String, Vec<String>)> {
    let mut dir: Option<&Path> = Some(root);
    while let Some(d) = dir {
        let modules = d.join("node_modules");
        if let Ok(text) = std::fs::read_to_string(modules.join("typescript/package.json")) {
            let v: serde_json::Value = serde_json::from_str(&text).ok()?;
            let major: u32 = v["version"].as_str()?.split('.').next()?.parse().ok()?;
            let tsc = modules.join(".bin/tsc");
            return (major >= 7 && tsc.is_file()).then(|| {
                (
                    tsc.to_string_lossy().into_owned(),
                    vec!["--lsp".into(), "--stdio".into()],
                )
            });
        }
        dir = d.parent();
    }
    None
}

/// The server from the project's own `node_modules/.bin` (the project's
/// root or a folder above it), as editors find it there first; else
/// `None`, and it's looked for on PATH and in the usual folders. Only
/// looks at files (D-174: language crates run no tools).
fn project_program(command: &str, root: &Path) -> Option<String> {
    let mut dir: Option<&Path> = Some(root);
    while let Some(d) = dir {
        let p: PathBuf = d.join("node_modules").join(".bin").join(command);
        if p.is_file() {
            return Some(p.to_string_lossy().into_owned());
        }
        dir = d.parent();
    }
    None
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

    /// A project's TypeScript 7 is its own server; an older one leaves it
    /// to `typescript-language-server` (D-370).
    #[test]
    fn typescript_7_is_its_own_server() {
        let dir = std::env::temp_dir().join("oxide-ts-native-server-test");
        let _ = std::fs::remove_dir_all(&dir);
        let ts = dir.join("node_modules/typescript");
        std::fs::create_dir_all(&ts).unwrap();
        std::fs::create_dir_all(dir.join("node_modules/.bin")).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("node_modules/.bin/tsc"), "").unwrap();
        std::fs::write(ts.join("package.json"), r#"{ "version": "7.0.2" }"#).unwrap();
        let (program, args) = native_server(&dir.join("src")).expect("TypeScript 7 serves");
        assert_eq!(PathBuf::from(program), dir.join("node_modules/.bin/tsc"));
        assert_eq!(args, ["--lsp", "--stdio"]);
        std::fs::write(ts.join("package.json"), r#"{ "version": "5.9.3" }"#).unwrap();
        assert_eq!(native_server(&dir), None, "TypeScript 5: the other server");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The server is found in the project's `node_modules/.bin`, or one
    /// above it.
    #[test]
    fn the_server_is_found_in_node_modules() {
        let dir = std::env::temp_dir().join("oxide-ts-node-modules-test");
        let bin = dir.join("node_modules/.bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::create_dir_all(dir.join("packages/app")).unwrap();
        std::fs::write(bin.join("typescript-language-server"), "").unwrap();
        let found = project_program("typescript-language-server", &dir.join("packages/app"));
        assert_eq!(
            found.map(PathBuf::from),
            Some(bin.join("typescript-language-server"))
        );
        assert_eq!(project_program("nothing-here", &dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
