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

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod tooling;

pub mod classes;
mod completion_detail;
mod external_docs;
mod imports;
mod inlay;
mod intentions;
mod jsdoc;
mod linters;
pub mod packages;
mod postfix;
mod rewrites;
pub mod run;
mod runnables;
mod server;
mod signature;
pub mod templates;
mod templates_more;

use server::{native_server, project_program};

use oxide_workbench::language::{
    CommentContribution, Companion, GrammarContribution, Language, LanguageContributions,
    LanguageServer, RunnablesContribution, SymbolIcons, repository_root, standard_semantic_capture,
};

const JAVASCRIPT: &str = include_str!("../queries/javascript.scm");
const JS_PARAMS: &str = include_str!("../queries/javascript-params.scm");
const JSX: &str = include_str!("../queries/jsx.scm");
/// Regex literals as regular expressions (D-531).
const JS_INJECTIONS: &str = include_str!("../queries/injections-javascript.scm");
const TYPESCRIPT: &str = include_str!("../queries/typescript.scm");
/// What implements and overrides what (D-492).
const TS_HIERARCHY: &str = include_str!("../queries/hierarchy-typescript.scm");
const JS_HIERARCHY: &str = include_str!("../queries/hierarchy-javascript.scm");
/// The shapes OxIDE's own intentions work on (D-505).
const INTENTIONS: &str = include_str!("../queries/intentions-typescript.scm");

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
    fn profiles(&self) -> Vec<Box<dyn oxide_workbench::profile::LanguageProfile>> {
        vec![Box::new(tooling::typescript::TypeScriptProfile)]
    }

    fn id(&self) -> &'static str {
        "typescript"
    }

    fn name(&self) -> &'static str {
        "JavaScript and TypeScript"
    }

    fn contributions(&self) -> LanguageContributions {
        // Prettier's server is OxIDE's own, run in process (D-911).
        oxide_lsp::register_in_process(
            tooling::typescript::prettier::COMMAND,
            tooling::typescript::prettier::serve,
        );
        let all: Vec<&'static str> = JS_EXTENSIONS
            .iter()
            .chain(TS_EXTENSIONS)
            .chain(TSX_EXTENSIONS)
            .copied()
            .collect();
        LanguageContributions {
            // Emmet in JSX (S23), HTML's.
            abbreviations: vec![oxide_lang_html::emmet::jsx_contribution(vec!["jsx", "tsx"])],
            // Its words for the spellchecker (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // How statements end, for Complete Current Statement (D-587).
            statements: vec![oxide_workbench::language::StatementsContribution {
                extensions: [JS_EXTENSIONS, TS_EXTENSIONS, TSX_EXTENSIONS].concat(),
                end: Some(';'),
                blocks: vec![
                    "if",
                    "else",
                    "while",
                    "for",
                    "do",
                    "switch",
                    "try",
                    "function",
                    "class",
                    "interface",
                    "enum",
                ],
            }],
            // What types in pairs (D-583).
            pairs: vec![oxide_workbench::language::PairsContribution::quotes(
                [JS_EXTENSIONS, TS_EXTENSIONS, TSX_EXTENSIONS].concat(),
                &['"', '\'', '`'],
            )],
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
            language_servers: vec![
                LanguageServer {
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
                    // TypeScript 6's compatibility package as the project's
                    // `typescript`, no 7 beside it (D-1069): its `tsserver`.
                    init_for: Some(server::primary_init),
                    install_hint: None,
                    command: "typescript-language-server".into(),
                    args: vec!["--stdio"],
                    // Never installed by OxIDE (D-370): used where it is.
                    npx_package: None,
                    init_options: Some(serde_json::json!({})),
                    settings: serde_json::json!({}),
                    on_start: None,
                    runtime_download: None,
                    // TypeScript 7's own watcher misses packages installed
                    // after it started; told of what it registers, it
                    // reads them (D-1122). typescript-language-server's
                    // tsserver watches for itself.
                    watch_files: oxide_workbench::language::FileWatch::Registered,
                    download: None,
                    env: Vec::new(),
                    reports_status: false,
                    root_for: repository_root,
                    semantic_capture: standard_semantic_capture,
                    consent: None,
                    companion: None,
                    settings_for: None,
                    // Its whole hover line, read into the lookup's row (D-1123).
                    // TypeScript's, though it serves JavaScript too (D-1125).
                    icon: Some(include_bytes!("../icons/typeScript.svg")),
                    completion_detail: Some(completion_detail::completion_row),
                    library_symbols: None,
                    wanted: None,
                },
                LanguageServer {
                    // TypeScript 6 beside 7 (D-519): its refactorings and fixes
                    // where the project has both.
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
                    launch_for: None,
                    init_for: Some(server::beside_init),
                    install_hint: None,
                    command: "typescript-language-server".into(),
                    args: vec!["--stdio"],
                    // Never installed by OxIDE (D-370): used where it is.
                    npx_package: None,
                    init_options: Some(serde_json::json!({})),
                    settings: serde_json::json!({}),
                    on_start: None,
                    runtime_download: None,
                    watch_files: oxide_workbench::language::FileWatch::Own,
                    download: None,
                    env: Vec::new(),
                    reports_status: false,
                    root_for: server::beside_root,
                    semantic_capture: standard_semantic_capture,
                    consent: None,
                    // Only once actions are asked for (D-1070): on a large
                    // project it holds the whole program again, gigabytes
                    // beside 7's, for refactorings alone.
                    companion: Some(Companion::plain(false).on_demand().when_stopping(
                        "TypeScript 6 may need more memory for this project: raise Settings › Languages & Frameworks › TypeScript › Memory for the service, then restart it",
                    )),
                    settings_for: None,
                    // TypeScript's, though it serves JavaScript too (D-1125).
                    icon: Some(include_bytes!("../icons/typeScript.svg")),
                    completion_detail: None,
                    library_symbols: None,
                    wanted: None,
                },
            ]
            .into_iter()
            // ESLint, oxlint, Biome and oxfmt where the project uses them
            // (D-910).
            .chain(linters::servers(all.clone()))
            .collect(),
            commands: vec![linters::commands(all.clone())],
            // Postfix completion (S25).
            postfix: postfix::contributions(
                &[JS_EXTENSIONS, &["jsx"]].concat(),
                &[TS_EXTENSIONS, TSX_EXTENSIONS].concat(),
            ),
            // Auto-import through the server's fixes (S25).
            imports: vec![imports::contribution(all.clone())],
            // External Documentation: MDN's or the package's page (S25).
            server_requests: vec![external_docs::request(all.clone())],
            // A class's file renamed with it (D-912).
            rename_files: all.clone(),
            // Change Signature (D-912).
            signatures: signature::contributions(TS_EXTENSIONS, TSX_EXTENSIONS, JS_EXTENSIONS),
            symbol_icons: ["JavaScript", "TypeScript", "TSX"]
                .into_iter()
                .map(|grammar| SymbolIcons {
                    grammar,
                    icon: symbol_icon,
                })
                .collect(),
            // The gutter's implements / implemented markers (D-492).
            hierarchy: hierarchy(),
            // OxIDE's own ⌥Enter intentions (D-505).
            intention_catalogue: intention_catalogue(),
            intentions: {
                // Fix Doc Comment (S19).
                let mut all = intentions();
                all.push(oxide_workbench::language::IntentionContribution {
                    extensions: [JS_EXTENSIONS, TS_EXTENSIONS, TSX_EXTENSIONS].concat(),
                    find: std::sync::Arc::new(jsdoc::fix_intentions),
                    hide_kinds: Vec::new(),
                    hide_titles: Vec::new(),
                    surround: Vec::new(),
                    unwrap: None,
                    find_at: None,
                });
                all
            },
            // JSDoc stubs on Enter (S19).
            keys: vec![oxide_workbench::language::KeysContribution {
                extensions: [JS_EXTENSIONS, TS_EXTENSIONS, TSX_EXTENSIONS].concat(),
                make: jsdoc::keys,
            }],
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
                // A page in Chrome or Edge, debugged (S25).
                run::browser_type(None),
            ],
            // js-debug (D-526), downloaded once (D-525): its server on Node,
            // reached over TCP; each plan names it.
            debug_adapters: vec![oxide_workbench::language::DebugAdapter {
                force_step_into: None,
                jump: None,
                continue_threads: None,
                tune: None,
                language: "typescript",
                extensions: all.clone(),
                adapter_id: "pwa-node",
                command: |_| "node".into(),
                args: Vec::new(),
                transport: oxide_workbench::language::DebugTransport::Listens,
                exception_filters: vec![
                    oxide_workbench::language::ExceptionFilter {
                        id: "uncaught",
                        label: "JavaScript: uncaught exceptions",
                        default: false,
                        function: None,
                        setting: None,
                    },
                    oxide_workbench::language::ExceptionFilter {
                        id: "all",
                        label: "JavaScript: caught exceptions",
                        default: false,
                        function: None,
                        setting: None,
                    },
                ],
                // Its stepping options (S19), under each plan's own.
                launch: run::debugger_launch,
                console: Some(oxide_workbench::language::DebugConsole {
                    title: "Debugger Console",
                    prompt: "> ",
                }),
                attach: Some(oxide_workbench::language::DebugAttach {
                    // js-debug opens Node's inspector in a running Node.
                    label: "Node.js",
                    accepts: |p| {
                        let n = p.name.to_lowercase();
                        n == "node" || n == "node.exe"
                    },
                    args: |p| serde_json::json!({ "request": "attach", "processId": p.pid.to_string() }),
                    wait_for: None,
                }),
            }],
            comments: vec![CommentContribution {
                extensions: all,
                line: Some("//"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            project_templates: templates::all()
                .into_iter()
                .chain(templates_more::all())
                .collect(),
            // The package manager that fetches servers and agents (D-408).
            settings: std::iter::once(packages::setting())
                .chain(inlay::settings())
                .chain(linters::settings())
                .chain(run::debugger_settings())
                .chain(imports::settings())
                .collect(),
            server_config: vec![
                oxide_workbench::language::ServerConfig {
                    language: "typescript",
                    apply: packages::configure,
                },
                // Inlay hints, which its servers send only when asked (D-909).
                oxide_workbench::language::ServerConfig {
                    language: "typescript",
                    apply: inlay::configure,
                },
                // Linters turned off (D-910).
                oxide_workbench::language::ServerConfig {
                    language: "typescript",
                    apply: linters::configure,
                },
                // How imports are written (S25).
                oxide_workbench::language::ServerConfig {
                    language: "typescript",
                    apply: imports::configure,
                },
            ],
            fetcher: Some(packages::fetch),
            ..Default::default()
        }
    }
}

/// A grammar with the family's scopes, folds, symbols and doc comments.
fn family(grammar: oxide_syntax::Grammar) -> Result<oxide_syntax::Grammar, String> {
    grammar
        .with_scopes(SCOPES)
        .with_folds(FOLDS, FOLD_RUNS)
        .with_doc_block_comments(&[("/**", "*/")])
        .with_symbols(SYMBOLS)
        .with_locals(&["variable_declarator"], LOCAL_SCOPES)
        .with_injections(JS_INJECTIONS)
}

/// JavaScript (with JSX): JSX's patterns, its parameters', then the rest.
/// The hierarchy finders: JavaScript's classes; TypeScript's and TSX's
/// classes and interfaces. Up by the supertypes' definitions (tsserver has
/// no "go to base"), down by implementations (the defaults).
/// How JavaScript and TypeScript write what the intentions engine writes.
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
        return_stmt: "return $x;",
        assign_stmt: "$v = $x;",
        ternary: Some("$c ? $a : $b"),
    };

/// OxIDE's own intentions for every grammar of the language (D-505).
fn intentions() -> Vec<oxide_workbench::language::IntentionContribution> {
    use oxide_workbench::language::IntentionContribution as I;
    [
        (JS_EXTENSIONS, tree_sitter_javascript::LANGUAGE),
        (TS_EXTENSIONS, tree_sitter_typescript::LANGUAGE_TYPESCRIPT),
        (TSX_EXTENSIONS, tree_sitter_typescript::LANGUAGE_TSX),
    ]
    .into_iter()
    .map(|(exts, lang)| I {
        extensions: exts.to_vec(),
        find: {
            let shared = oxide_workbench::intentions_query::finder(
                lang.into(),
                INTENTIONS,
                INTENTION_SYNTAX,
            )
            .expect("bundled intentions query compiles");
            let lang: oxide_syntax::tree_sitter::Language = lang.into();
            std::sync::Arc::new(move |text: &str, at: std::ops::Range<usize>| {
                let mut out = shared(text, at.clone());
                out.extend(intentions::find(&lang, text, at));
                out
            })
        },
        hide_kinds: Vec::new(),
        surround: SURROUND.to_vec(),
        find_at: None,
        hide_titles: Vec::new(),
        unwrap: Some(
            oxide_workbench::intentions_query::unwrapper(lang.into(), INTENTIONS)
                .expect("bundled intentions query compiles"),
        ),
    })
    .collect()
}

/// Surround With's templates (⌥⌘T, D-507), WebStorm's.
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
            tail: "} catch ($0e) {\n}",
        },
        T {
            title: "try / finally",
            head: "try {",
            tail: "} finally {\n$0}",
        },
        T {
            title: "try / catch / finally",
            head: "try {",
            tail: "} catch ($0e) {\n} finally {\n}",
        },
        T {
            title: "{ }",
            head: "{$0",
            tail: "}",
        },
    ]
};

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

    /// TypeScript 6 beside 7 starts when actions are asked for, not with
    /// the files, and says what to do when it runs out of memory (D-1070).
    #[test]
    fn typescript_6_beside_7_waits_to_be_asked() {
        let servers = TypeScript.contributions().language_servers;
        let main = &servers[0];
        assert!(main.companion.is_none());
        assert!(
            main.init_for.is_some(),
            "the compatibility package's tsserver"
        );
        // The companion that runs `typescript-language-server` (the
        // linters run their own programs).
        let beside = servers
            .iter()
            .find(|s| s.companion.is_some() && s.command == "typescript-language-server")
            .expect("TypeScript 6 beside 7");
        let c = beside.companion.expect("a companion");
        assert!(c.on_demand);
        assert!(
            c.when_stopping
                .is_some_and(|a| a.contains("Memory for the service"))
        );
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

#[cfg(test)]
mod intention_tests {
    use oxide_workbench::intentions_query::apply;

    /// The intentions at `|` (or the `[…]` selection) in `src`: (id, the
    /// text after applying it).
    fn at(ext: &str, src: &str) -> Vec<(&'static str, String)> {
        // The caret is the first `|` of an odd run (`||` is an operator,
        // `|||` a caret before one); else `[…]` is the selection.
        let b = src.as_bytes();
        let caret = (0..b.len()).find(|&i| {
            let run = b[i..].iter().take_while(|&&c| c == b'|').count();
            run % 2 == 1 && (i == 0 || b[i - 1] != b'|')
        });
        let (text, range) = match (caret, src.find('['), src.find(']')) {
            (Some(i), _, _) => (format!("{}{}", &src[..i], &src[i + 1..]), i..i),
            (None, Some(a), Some(b)) => (src.replacen('[', "", 1).replacen(']', "", 1), a..b - 1),
            _ => panic!("no caret in {src}"),
        };
        let all = super::intentions();
        let f = all.iter().find(|f| f.extensions.contains(&ext)).unwrap();
        (f.find)(&text, range)
            .into_iter()
            .map(|i| (i.id, apply(&text, &i.edits)))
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

    #[test]
    fn invert_if_negates_and_swaps() {
        let src = "function f(a, b) {\n  i|f (a < b && b > 0) {\n    return 1;\n  } else {\n    return 2;\n  }\n}\n";
        assert_eq!(
            one("ts", "invert-if", src),
            "function f(a, b) {\n  if (a >= b || b <= 0) {\n    return 2;\n  } else {\n    return 1;\n  }\n}\n"
        );
        // A not goes, its parentheses too; literals flip.
        assert!(
            one("js", "invert-if", "if (|!(x)) { a(); } else { b(); }")
                .starts_with("if (x) { b(); }")
        );
        assert!(
            one("ts", "invert-if", "if (|true) { a(); } else { b(); }").starts_with("if (false)")
        );
        // A call is negated as a whole.
        assert!(
            one("ts", "invert-if", "if (|ok(x)) { a(); } else { b(); }").starts_with("if (!ok(x))")
        );
        // An `||` under `&&` gets parentheses: !(a || b) && c → …
        assert!(
            one(
                "ts",
                "invert-if",
                "if (|(a || b) && c) { x(); } else { y(); }"
            )
            .starts_with("if (!a && !b || !c)")
        );
    }

    #[test]
    fn invert_if_needs_an_else_block_and_the_caret_in_its_head() {
        let ids = |s: &str| at("ts", s).into_iter().map(|x| x.0).collect::<Vec<_>>();
        assert!(!ids("if (|a) { x(); }").contains(&"invert-if"), "no else");
        assert!(
            !ids("if (|a) { x(); } else if (b) { y(); }").contains(&"invert-if"),
            "else if"
        );
        assert!(
            !ids("if (a) { x|(); } else { y(); }").contains(&"invert-if"),
            "in a block"
        );
    }

    #[test]
    fn nested_ifs_merge() {
        let src = "function f() {\n  i|f (a || b) {\n    if (c) {\n      go();\n      more();\n    }\n  }\n}\n";
        assert_eq!(
            one("ts", "merge-ifs", src),
            "function f() {\n  if ((a || b) && c) {\n    go();\n    more();\n  }\n}\n"
        );
        let ids: Vec<_> = at("ts", "i|f (a) {\n  if (b) { x(); }\n  y();\n}\n")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(!ids.contains(&"merge-ifs"), "more than the inner if");
    }

    #[test]
    fn ternaries_invert_and_become_ifs() {
        assert_eq!(
            one("ts", "invert-ternary", "const m = a > |b ? a : b;"),
            "const m = a <= b ? b : a;"
        );
        let src = "function f(a, b) {\n  return a > b ? |a : b;\n}\n";
        assert_eq!(
            one("ts", "ternary-to-if", src),
            "function f(a, b) {\n  if (a > b) {\n    return a;\n  } else {\n    return b;\n  }\n}\n"
        );
        assert_eq!(
            one("js", "ternary-to-if", "x = c ? |1 : 2;\n"),
            "if (c) {\n    x = 1;\n} else {\n    x = 2;\n}\n"
        );
        let ids: Vec<_> = at("ts", "const m = c ? |1 : 2;")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(
            !ids.contains(&"ternary-to-if"),
            "a const can't be assigned twice"
        );
    }

    #[test]
    fn binaries_flip_and_de_morgan() {
        assert_eq!(one("ts", "flip-binary", "if (a <| b) {}"), "if (b > a) {}");
        assert_eq!(one("ts", "flip-binary", "x = a ==|= b;"), "x = b === a;");
        assert_eq!(one("ts", "flip-binary", "x = a &|& b;"), "x = b && a;");
        let ids: Vec<_> = at("ts", "x = f() <| g();")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(!ids.contains(&"flip-binary"), "calls keep their order");
        assert!(at("ts", "x = a + b| ;").is_empty(), "not on the operator");
        assert_eq!(
            one("ts", "de-morgan", "if (a < b &|& b > 0) {}"),
            "if (!(a >= b || b <= 0)) {}"
        );
        assert_eq!(one("ts", "de-morgan", "x = !(a |&& !b);"), "x = !a || b;");
        assert_eq!(
            one("ts", "de-morgan", "x = c && !(a ||| b);"),
            "x = c && !a && !b;"
        );
        assert_eq!(
            one("ts", "de-morgan", "x = c || !([a && b]);"),
            "x = c || !a || !b;"
        );
        assert_eq!(
            one("ts", "de-morgan", "x = c && !(a |&& b);"),
            "x = c && (!a || !b);"
        );
        // A selection covering the expression works too.
        assert_eq!(one("ts", "de-morgan", "x = [a || b];"), "x = !(!a && !b);");
    }

    fn caret_at(text: &str, i: &oxide_workbench::language::Intention) -> String {
        let mut t = apply(text, &i.edits);
        t.insert(i.caret.unwrap(), '|');
        t
    }

    #[test]
    fn surround_with_indents_the_lines_and_places_the_caret() {
        let all = super::intentions();
        let ts = all.iter().find(|f| f.extensions.contains(&"ts")).unwrap();
        let text = "function f() {\n  a();\n\n  b();\n}\n";
        // The selection from inside `a();` to inside `b();`: both lines.
        let found = oxide_workbench::intentions_query::surround(text, 18..25, &ts.surround);
        let by = |t: &str| found.iter().find(|i| i.title == t).unwrap();
        assert_eq!(
            caret_at(text, by("if")),
            "function f() {\n  if (|) {\n    a();\n\n    b();\n  }\n}\n"
        );
        assert_eq!(
            caret_at(text, by("try / catch")),
            "function f() {\n  try {\n    a();\n\n    b();\n  } catch (|e) {\n  }\n}\n"
        );
        // No selection: the caret's line; a selection ending at a line's
        // start leaves that line out.
        let one = oxide_workbench::intentions_query::surround(text, 18..18, &ts.surround);
        assert_eq!(
            apply(text, &one[0].edits),
            "function f() {\n  if () {\n    a();\n  }\n\n  b();\n}\n"
        );
        let ends = oxide_workbench::intentions_query::surround(text, 15..22, &ts.surround);
        assert_eq!(apply(text, &ends[0].edits), apply(text, &one[0].edits));
    }

    #[test]
    fn unwrap_keeps_a_blocks_contents() {
        let all = super::intentions();
        let ts = all.iter().find(|f| f.extensions.contains(&"ts")).unwrap();
        let unwrap = ts.unwrap.as_ref().unwrap();
        let text = "function f() {\n  while (x) {\n    if (a) {\n      go();\n      // why\n      more();\n    } else {\n      no();\n    }\n  }\n}\n";
        let at = text.find("go").unwrap();
        let found = unwrap(text, at..at);
        let titles: Vec<_> = found
            .iter()
            .filter(|i| i.id == "unwrap")
            .map(|i| i.title.as_str())
            .collect();
        assert_eq!(titles, ["Unwrap 'if...'", "Unwrap 'while...'"]);
        let found: Vec<_> = found.into_iter().filter(|i| i.id == "unwrap").collect();
        assert_eq!(
            apply(text, &found[0].edits),
            "function f() {\n  while (x) {\n    go();\n    // why\n    more();\n  }\n}\n"
        );
        assert_eq!(
            apply(text, &found[1].edits),
            "function f() {\n  if (a) {\n    go();\n    // why\n    more();\n  } else {\n    no();\n  }\n}\n"
        );
        // IntelliJ's Remove beside each Unwrap: the statement and its
        // lines gone.
        let at = text.find("go").unwrap();
        let found = unwrap(text, at..at);
        let titles: Vec<_> = found.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "Unwrap 'if...'",
                "Remove 'if...'",
                "Unwrap 'while...'",
                "Remove 'while...'"
            ]
        );
        assert_eq!(apply(text, &found[3].edits), "function f() {\n}\n");
        assert_eq!(
            apply(text, &found[1].edits),
            "function f() {\n  while (x) {\n  }\n}\n"
        );
        let at = text.find("no()").unwrap();
        let found = unwrap(text, at..at);
        assert_eq!(found[0].title, "Unwrap 'else...'");
        assert!(!found.iter().any(|i| i.title == "Remove 'else...'"));
        assert_eq!(
            apply(text, &found[0].edits),
            "function f() {\n  while (x) {\n    no();\n  }\n}\n"
        );
    }

    #[test]
    fn if_else_becomes_a_ternary() {
        assert_eq!(
            one(
                "ts",
                "if-to-ternary",
                "function f() {\n  i|f (a) {\n    return 1;\n  } else {\n    return 2;\n  }\n}"
            ),
            "function f() {\n  return a ? 1 : 2;\n}"
        );
        assert_eq!(
            one("js", "if-to-ternary", "i|f (a) x = 1; else { x = 2; }"),
            "x = a ? 1 : 2;"
        );
        let ids: Vec<_> = at("ts", "i|f (a) { x = 1; } else { y = 2; }")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(!ids.contains(&"if-to-ternary"), "different targets");
    }

    #[test]
    fn arrows_and_functions_convert() {
        assert_eq!(
            one(
                "ts",
                "to-function",
                "export const a|dd = async <T>(a: T, b: number): Promise<T> => {\n  return a;\n};"
            ),
            "export async function add<T>(a: T, b: number): Promise<T> {\n  return a;\n}"
        );
        assert_eq!(
            one("js", "to-function", "  const s|q = x => x * x;"),
            "  function sq(x) {\n    return x * x;\n  }"
        );
        let ids: Vec<_> = at("js", "const f| = () => this.x;")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(!ids.contains(&"to-function"), "`this` would change");
        assert_eq!(
            one(
                "ts",
                "to-arrow",
                "function a|dd(a: number): number { return a; }"
            ),
            "const add = (a: number): number => { return a; };"
        );
        let ids: Vec<_> = at("js", "function f|() { return arguments[0]; }")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(!ids.contains(&"to-arrow"), "`arguments` would change");
    }

    #[test]
    fn concatenations_become_templates() {
        assert_eq!(
            one(
                "ts",
                "to-template",
                "const s = \"x\" + a |+ 'it\\'s `y`' + (b + 1);"
            ),
            "const s = `x${a}it's \\`y\\`${b + 1}`;"
        );
        assert_eq!(
            one("js", "to-template", "s = n +| \"px\";"),
            "s = `${n}px`;"
        );
        let ids: Vec<_> = at("js", "s = 1 + 2 |+ \"a\";")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(!ids.contains(&"to-template"), "1 + 2 is a sum");
    }

    #[test]
    fn for_each_and_for_of_convert() {
        assert_eq!(
            one(
                "ts",
                "foreach-to-for-of",
                "  items.forEa|ch((x: number) => {\n    use(x);\n  });"
            ),
            "  for (const x of items) {\n    use(x);\n  }"
        );
        assert_eq!(
            one("js", "foreach-to-for-of", "xs.forEa|ch(({ a }) => log(a));"),
            "for (const { a } of xs) {\n  log(a);\n}"
        );
        let ids: Vec<_> = at("js", "xs.forEa|ch((x) => { if (x) return; use(x); });")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(
            !ids.contains(&"foreach-to-for-of"),
            "return would mean continue"
        );
        let ids: Vec<_> = at("js", "xs.forEa|ch((x, i) => use(x, i));")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(
            !ids.contains(&"foreach-to-for-of"),
            "the index has no for…of"
        );
        assert_eq!(
            one(
                "ts",
                "for-of-to-foreach",
                "f|or (const x of items) {\n  use(x);\n}"
            ),
            "items.forEach((x) => {\n  use(x);\n});"
        );
        let ids: Vec<_> = at("ts", "f|or (const x of items) {\n  if (x) break;\n}")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(!ids.contains(&"for-of-to-foreach"), "break");
        let ids: Vec<_> = at("ts", "f|or (const k in obj) {\n  use(k);\n}")
            .into_iter()
            .map(|x| x.0)
            .collect();
        assert!(!ids.contains(&"for-of-to-foreach"), "for…in");
    }

    #[test]
    fn declarations_split() {
        assert_eq!(
            one("ts", "split-declaration", "  let x| = 1, y: number = 2;"),
            "  let x = 1;\n  let y: number = 2;"
        );
    }

    #[test]
    fn javascript_and_tsx_share_it() {
        assert_eq!(
            one("tsx", "flip-binary", "const v = <A x={a <| b} />;"),
            "const v = <A x={b > a} />;"
        );
        assert_eq!(
            one("js", "invert-ternary", "y = |c ? 1 : 2;"),
            "y = !c ? 2 : 1;"
        );
    }

    fn none(ext: &str, id: &str, src: &str) -> bool {
        !at(ext, src).iter().any(|x| x.0 == id)
    }

    #[test]
    fn arrow_bodies_and_templates() {
        assert_eq!(
            one("ts", "arrow-add-braces", "const f = (a) =|> ({ a });"),
            "const f = (a) => {\n  return { a };\n};"
        );
        assert_eq!(
            one(
                "ts",
                "arrow-remove-braces",
                "const f = x =|> {\n  return { x };\n};"
            ),
            "const f = x => ({ x });"
        );
        assert!(none(
            "ts",
            "arrow-remove-braces",
            "const f = x =|> { go(x); };"
        ));
        assert_eq!(
            one("js", "template-to-concat", "s = `a${x}b ${y + 1}\"|`;"),
            "s = \"a\" + x + \"b \" + (y + 1) + \"\\\"\";"
        );
        assert_eq!(
            one("js", "template-to-concat", "s = `${a}${|b}`;"),
            "s = \"\" + a + b;"
        );
        assert!(none("js", "template-to-concat", "s = tag`a|${x}`;"));
    }

    #[test]
    fn shorthand_and_quotes() {
        assert_eq!(
            one("ts", "expand-shorthand", "const o = { |a, b: 1 };"),
            "const o = { a: a, b: 1 };"
        );
        assert_eq!(
            one("ts", "use-shorthand", "const o = { a: |a };"),
            "const o = { a };"
        );
        assert_eq!(
            one("ts", "use-shorthand", "const { a: |a, b } = o;"),
            "const { a, b } = o;"
        );
        assert_eq!(
            one("js", "to-double-quotes", "s = 'it\\'s \"|x\"';"),
            "s = \"it's \\\"x\\\"\";"
        );
        assert_eq!(one("js", "to-single-quotes", "s = \"|x\";"), "s = 'x';");
        assert!(none("tsx", "to-single-quotes", "const e = <a b=\"|x\" />;"));
    }

    #[test]
    fn statement_braces() {
        assert_eq!(
            one("js", "add-braces", "  i|f (a) go();"),
            "  if (a) {\n    go();\n  }"
        );
        assert_eq!(
            one("js", "add-braces", "if (a) {\n  x();\n} el|se go();"),
            "if (a) {\n  x();\n} else {\n  go();\n}"
        );
        assert_eq!(
            one("js", "remove-braces", "wh|ile (a) {\n  go();\n}"),
            "while (a) go();"
        );
        assert!(
            none(
                "js",
                "remove-braces",
                "i|f (a) {\n  if (b) x();\n} else y();"
            ),
            "the else would move"
        );
        assert!(none("js", "remove-braces", "i|f (a) {\n  let x = 1;\n}"));
    }

    #[test]
    fn var_and_declarations() {
        assert_eq!(
            one("js", "var-to-let", "v|ar a = 1, b = 2;\nuse(a, b);"),
            "const a = 1, b = 2;\nuse(a, b);"
        );
        assert_eq!(
            one(
                "js",
                "var-to-let",
                "function f() {\n  v|ar n = 0;\n  n++;\n}"
            ),
            "function f() {\n  let n = 0;\n  n++;\n}"
        );
        assert!(
            none("js", "var-to-let", "use(a);\nv|ar a = 1;"),
            "used before"
        );
        assert!(
            none("js", "var-to-let", "if (x) {\n  v|ar a = 1;\n}\nuse(a);"),
            "in a block"
        );
        assert_eq!(
            one("ts", "split-assignment", "  const |x: number = f();"),
            "  let x: number;\n  x = f();"
        );
        assert_eq!(
            one(
                "ts",
                "join-assignment",
                "let |x: string;\nx = 'a';\nuse(x);"
            ),
            "let x: string = 'a';\nuse(x);"
        );
    }

    #[test]
    fn indexed_for_becomes_for_of() {
        assert_eq!(
            one(
                "ts",
                "indexed-for-to-for-of",
                "f|or (let i = 0; i < this.items.length; i++) {\n  use(this.items[i], this.items[i].x);\n}"
            ),
            "for (const item of this.items) {\n  use(item, item.x);\n}"
        );
        assert_eq!(
            one(
                "js",
                "indexed-for-to-for-of",
                "f|or (let k = 0; k < entries.length; ++k) log(entries[k]);"
            ),
            "for (const entry of entries) log(entry);"
        );
        assert!(
            none(
                "js",
                "indexed-for-to-for-of",
                "f|or (let i = 0; i < xs.length; i++) log(i, xs[i]);"
            ),
            "the index itself"
        );
        assert!(
            none(
                "js",
                "indexed-for-to-for-of",
                "f|or (let i = 0; i < xs.length; i++) xs[i] = 0;"
            ),
            "written"
        );
    }

    #[test]
    fn if_and_switch() {
        let src = "  i|f (k === 1) {\n    a();\n  } else if (k === 2 || k === 'x') {\n    if (y) {\n      b();\n    }\n    return;\n  } else {\n    c();\n  }";
        assert_eq!(
            one("ts", "if-to-switch", src),
            "  switch (k) {\n    case 1:\n      a();\n      break;\n    case 2:\n    case 'x':\n      if (y) {\n        b();\n      }\n      return;\n    default:\n      c();\n  }"
        );
        assert!(
            none(
                "ts",
                "if-to-switch",
                "i|f (k === 1) a(); else if (j === 2) b();"
            ),
            "two subjects"
        );
        assert!(none("ts", "if-to-switch", "i|f (k === 1) a();"), "one case");
        let src = "sw|itch (k) {\n  case 1:\n  case 2:\n    a();\n    break;\n  case 3:\n    return b();\n  default:\n    c();\n}";
        assert_eq!(
            one("ts", "switch-to-if", src),
            "if (k === 1 || k === 2) {\n  a();\n} else if (k === 3) {\n  return b();\n} else {\n  c();\n}"
        );
        assert!(
            none(
                "ts",
                "switch-to-if",
                "sw|itch (k) {\n  case 1:\n    a();\n  case 2:\n    b();\n}"
            ),
            "falls through"
        );
    }

    #[test]
    fn chains_and_nullish() {
        assert_eq!(
            one(
                "ts",
                "optional-chain",
                "x = a && a.b |&& a.b[c] && a.b[c]();"
            ),
            "x = a?.b?.[c]?.();"
        );
        assert!(none("ts", "optional-chain", "x = a |&& b.c;"));
        assert_eq!(
            one("ts", "to-nullish", "y = a != null |? a : b || c;"),
            "y = a ?? (b || c);"
        );
        assert_eq!(
            one(
                "ts",
                "to-nullish",
                "y = a.b === null || a.b === undefined |? d : a.b;"
            ),
            "y = a.b ?? d;"
        );
        assert!(
            none("ts", "to-nullish", "y = a !== null |? a : b;"),
            "undefined isn't tested"
        );
    }

    #[test]
    fn destructuring() {
        assert_eq!(
            one(
                "ts",
                "object-destructuring",
                "const a = o.a;\nconst |c = o.b;\nconst d = p.d;"
            ),
            "const { a, b: c } = o;\nconst d = p.d;"
        );
        assert_eq!(
            one(
                "js",
                "array-destructuring",
                "let |x = pt[0];\nlet z = pt[2];"
            ),
            "let [x, , z] = pt;"
        );
        assert!(none("ts", "object-destructuring", "const |a = o?.a;"));
    }

    #[test]
    fn promise_chains_become_async() {
        assert_eq!(
            one(
                "ts",
                "to-async",
                "function |load(id: string) {\n  return fetch(url(id))\n    .then((res) => res.json())\n    .then((data) => {\n      log(data);\n      return data.items;\n    });\n}"
            ),
            "async function load(id: string) {\n  const res = await fetch(url(id));\n  const data = await res.json();\n  log(data);\n  return data.items;\n}"
        );
        assert_eq!(
            one(
                "js",
                "to-async",
                "const save = (|x) => {\n  return put(x).then(() => done()).catch((e) => fallback(e)).finally(() => close());\n};"
            ),
            "const save = async (x) => {\n  try {\n    await put(x);\n    return await done();\n  } catch (e) {\n    return fallback(e);\n  } finally {\n    close();\n  }\n};"
        );
        assert!(
            none(
                "js",
                "to-async",
                "function |f() {\n  return p.then(ok, fail);\n}"
            ),
            "then with two callbacks"
        );
        assert!(
            none(
                "js",
                "to-async",
                "function |f() {\n  return p.then((x) => { if (x) return 1; return 2; });\n}"
            ),
            "an early return"
        );
        assert!(none(
            "js",
            "to-async",
            "async function |f() {\n  return p.then((x) => x);\n}"
        ));
    }

    #[test]
    fn jsx_wraps_in_a_fragment() {
        assert_eq!(
            one("tsx", "wrap-fragment", "const e = <|A b={1} />;"),
            "const e = <><A b={1} /></>;"
        );
        assert_eq!(
            one(
                "tsx",
                "wrap-fragment",
                "  return (\n    <|div>\n      hi\n    </div>\n  );"
            ),
            "  return (\n    <>\n      <div>\n        hi\n      </div>\n    </>\n  );"
        );
    }

    #[test]
    fn require_and_jsx() {
        assert_eq!(
            one("js", "require-to-import", "const x = req|uire('m');"),
            "import x from 'm';"
        );
        assert_eq!(
            one(
                "js",
                "require-to-import",
                "const { a, b: c } = req|uire(\"n\");"
            ),
            "import { a, b as c } from \"n\";"
        );
        assert_eq!(
            one("js", "require-to-import", "const y = req|uire('m').z"),
            "import { z as y } from 'm'"
        );
        assert_eq!(
            one("js", "require-to-import", "req|uire('side');"),
            "import 'side';"
        );
        assert!(none(
            "js",
            "require-to-import",
            "function f() {\n  const x = req|uire('m');\n}"
        ));
        assert_eq!(
            one("tsx", "jsx-wrap-braces", "const e = <A b=\"|x\" />;"),
            "const e = <A b={\"x\"} />;"
        );
        assert_eq!(
            one("tsx", "jsx-remove-braces", "const e = <A c={'|y'} />;"),
            "const e = <A c='y' />;"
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
        "to-function",
        "Convert to function declaration",
        "An arrow function or function expression assigned to a constant becomes a function declaration.",
    ),
    (
        "to-arrow",
        "Convert to arrow function",
        "A function expression or declaration that doesn't use 'this' or 'arguments' becomes an arrow function.",
    ),
    (
        "to-template",
        "Replace with template string",
        "A string concatenation becomes a template string with the values in place.",
    ),
    (
        "template-to-concat",
        "Replace with string concatenation",
        "A template string becomes a concatenation of strings and values.",
    ),
    (
        "split-declaration",
        "Split into separate declarations",
        "A declaration of several variables becomes one declaration each.",
    ),
    (
        "split-assignment",
        "Split into declaration and assignment",
        "A declaration with an initializer becomes a declaration and an assignment.",
    ),
    (
        "join-assignment",
        "Join declaration and assignment",
        "A declaration followed by an assignment to it becomes one declaration with an initializer.",
    ),
    (
        "foreach-to-for-of",
        "Replace 'forEach' with 'for…of'",
        "An array's forEach call with a function becomes a for…of loop.",
    ),
    (
        "for-of-to-foreach",
        "Replace 'for…of' with 'forEach'",
        "A for…of loop becomes a forEach call with an arrow function.",
    ),
    (
        "indexed-for-to-for-of",
        "Replace indexed 'for' with 'for…of'",
        "A for loop over an array's indices that only reads its elements becomes a for…of loop.",
    ),
    (
        "expand-shorthand",
        "Expand shorthand property",
        "A shorthand property '{ a }' becomes '{ a: a }'.",
    ),
    (
        "use-shorthand",
        "Use shorthand property",
        "A property whose value is a variable of the same name becomes shorthand.",
    ),
    (
        "arrow-add-braces",
        "Add braces to arrow function",
        "An arrow function's expression body becomes a block returning it.",
    ),
    (
        "arrow-remove-braces",
        "Remove braces from arrow function",
        "An arrow function whose block only returns an expression gets that expression as its body.",
    ),
    (
        "add-braces",
        "Add braces to statement",
        "An 'if', 'else', 'for' or 'while' with a single statement gets braces around it.",
    ),
    (
        "remove-braces",
        "Remove braces from statement",
        "An 'if', 'else', 'for' or 'while' whose block holds one statement loses its braces.",
    ),
    (
        "var-to-let",
        "Convert 'var' to 'let' or 'const'",
        "A 'var' declaration becomes 'const' if it's never assigned again, else 'let'.",
    ),
    (
        "if-to-switch",
        "Replace 'if' with 'switch'",
        "A chain of 'if … else if' comparing one value with constants becomes a 'switch'.",
    ),
    (
        "switch-to-if",
        "Replace 'switch' with 'if'",
        "A 'switch' becomes a chain of 'if … else if'.",
    ),
    (
        "optional-chain",
        "Convert to optional chain expression",
        "Checks such as 'a && a.b && a.b.c' become 'a?.b?.c'.",
    ),
    (
        "to-nullish",
        "Replace with '??'",
        "'a !== null && a !== undefined ? a : b' and similar checks become 'a ?? b'.",
    ),
    (
        "require-to-import",
        "Convert require to import",
        "A 'const x = require(\"m\")' becomes an import declaration.",
    ),
    (
        "jsx-wrap-braces",
        "Wrap attribute value in braces",
        "A JSX attribute's string value becomes an expression in braces.",
    ),
    (
        "jsx-remove-braces",
        "Remove braces from attribute value",
        "A JSX attribute whose value is a string in braces becomes the string.",
    ),
    (
        "wrap-fragment",
        "Wrap in fragment",
        "Several JSX elements side by side get wrapped in a fragment.",
    ),
    (
        "to-async",
        "Convert to async function",
        "A function using promise chains ('.then') becomes an async function with 'await'.",
    ),
    (
        "extract-interface",
        "Extract interface",
        "A class's public members become an interface the class implements.",
    ),
    (
        "extract-superclass",
        "Extract superclass",
        "Members of a class move up into a new class it extends.",
    ),
    (
        "pull-members-up",
        "Pull members up",
        "A member of a class moves up into the class it extends.",
    ),
    (
        "introduce-field",
        "Introduce field",
        "A constructor parameter or a local's value becomes a field of the class.",
    ),
    (
        "jsdoc-fix",
        "Fix doc comment",
        "A JSDoc comment gets a @param for each parameter, in order, and drops those for parameters that are gone.",
    ),
];
