//! The Swift language (ADR 0006, D-331): what OxIDE knows about Swift,
//! whatever builds it. Contributes:
//! - the tree-sitter grammar (`tree-sitter-swift`) with OxIDE's curated
//!   highlights (`queries/highlights.scm`), sticky headers and folds,
//!   Structure and breadcrumb symbols (types told apart by their
//!   `declaration_kind`; locals left out), and doc comments rendered in
//!   place;
//! - the `.swift` file icon and symbol icons;
//! - sourcekit-lsp as the language server and lldb-dap as the debugger,
//!   both from the **toolchain** chosen in Settings ▸ Languages &
//!   Frameworks ▸ Swift (`toolchains`): Automatic (the project's
//!   `.swift-version` through swiftly, else the PATH's), or any Xcode,
//!   swift.org or swiftly toolchain found.
//!
//! SwiftPM and Xcode projects (sync, tool window, previews) are the Swift
//! profile's (`oxide-lang-swift`'s tooling (`src/tooling/swift`)).

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
pub mod tooling;

pub mod previews;
pub mod run;
pub mod runnables;
pub mod templates;
pub mod toolchains;
pub mod xcode;

use std::path::{Path, PathBuf};

use oxide_workbench::language::{
    CommentContribution, DebugAdapter, FileIcon, GrammarContribution, Language,
    LanguageContributions, LanguageServer, RunnablesContribution, ServerConfig, SymbolIcons,
    repository_root, standard_semantic_capture,
};
use oxide_workbench::settings::{SettingDef, Settings};
use serde_json::json;

pub struct Swift;

/// The Swift page in Settings.
const PAGE: &str = "Languages & Frameworks/Swift";
/// The toolchain setting: `auto` or a `toolchains::Toolchain::id`.
pub const TOOLCHAIN: &str = "swift.toolchain";

pub const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
/// The shapes OxIDE's own intentions work on (D-512).
const INTENTIONS: &str = include_str!("../queries/intentions.scm");
/// What implements and overrides what (D-496).
const HIERARCHY: &str = include_str!("../queries/hierarchy.scm");

impl Language for Swift {
    fn profiles(&self) -> Vec<Box<dyn oxide_workbench::profile::LanguageProfile>> {
        vec![Box::new(tooling::swift::SwiftProfile)]
    }

    fn id(&self) -> &'static str {
        "swift"
    }

    fn name(&self) -> &'static str {
        "Swift"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // How statements end, for Complete Current Statement (D-587).
            statements: vec![oxide_workbench::language::StatementsContribution {
                extensions: vec!["swift"],
                end: None,
                blocks: vec!["if", "else", "while", "for", "guard", "switch", "func", "class", "struct", "enum", "protocol", "extension"],
            }],
            // OxIDE's own ⌥Enter intentions, Surround With, Unwrap (D-512).
            intentions: intentions(),
            intention_catalogue: intention_catalogue(),
            // The gutter's implements / implemented markers (D-496).
            hierarchy: vec![hierarchy()],
            // New ▸ in the project view (D-426).
            new_files: vec![
                oxide_workbench::language::NewFileType {
                    title: "Swift File",
                    extension: "swift",
                },
            ],
            grammars: vec![GrammarContribution {
                names: vec!["swift"],
                extensions: vec!["swift", "swiftinterface"],
                make: std::sync::Arc::new(grammar),
            }],
            comments: vec![CommentContribution {
                extensions: vec!["swift", "swiftinterface"],
                line: Some("//"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: vec!["swift", "swiftinterface"],
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/swiftFile.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            language_servers: vec![LanguageServer {
                language_id: "swift",
                extensions: vec!["swift", "swiftinterface"],
                command: "sourcekit-lsp".into(),
                args: Vec::new(),
                npx_package: None,
                document_languages: Vec::new(),
                home_dirs: Vec::new(),
                program_for: Some(program_for),
                launch_for: None,
                init_for: None,
                install_hint: None,
                init_options: None,
                on_start: None,
                runtime_download: None,
                watch_files: oxide_workbench::language::FileWatch::Own,
                download: None,
                env: Vec::new(),
                reports_status: false,
                settings: json!({}),
                root_for: project_root,
                semantic_capture,
                consent: None,
                companion: None,
                settings_for: None,
                icon: None,
                completion_detail: None,
                library_symbols: None,
                wanted: None,
            }],
            symbol_icons: vec![SymbolIcons {
                grammar: "Swift",
                icon: symbol_icon,
            }],
            settings: vec![
                SettingDef::choice_with(
                    TOOLCHAIN,
                    "Toolchain",
                    PAGE,
                    toolchain_choices,
                    "auto",
                )
                .help("sourcekit-lsp, lldb-dap and builds use it. Automatic follows the project's .swift-version (through swiftly), else the swift on the PATH (xcode-select's Xcode).")
                .per_project()
                .section("Toolchain"),
            ],
            server_config: vec![ServerConfig {
                language: "swift",
                apply: configure,
            }],
            debug_adapters: vec![DebugAdapter {
                force_step_into: None,
                // LLDB's `thread jump` (S22): lldb-dap has no `goto` (a backtick: a command, not an expression).
                jump: Some(|path, line| format!("`thread jump --file \"{}\" --line {}", path.display(), line + 1)),
                // Frozen threads (S22): LLDB's `thread continue` with the
                // others' indexes, from its `thread list`.
                continue_threads: Some(oxide_workbench::language::ContinueThreads {
                    list: "`thread list",
                    command: lldb_continue,
                }),
                tune: None,
                language: "swift",
                extensions: vec!["swift"],
                adapter_id: "lldb-dap",
                args: Vec::new(),
                transport: oxide_workbench::language::DebugTransport::Stdio,
                command: |s| tool(s, "lldb-dap"),
                exception_filters: Vec::new(),
                launch: |_| json!({ "sourceLanguages": ["swift"] }),
                console: Some(oxide_workbench::language::DebugConsole {
                    title: "LLDB",
                    prompt: "(lldb) ",
                }),
                attach: Some(oxide_workbench::language::DebugAttach {
                    // The same lldb-dap as Rust's: listed once.
                    label: "Native (LLDB)",
                    accepts: |_| true,
                    args: |p| serde_json::json!({ "request": "attach", "pid": p.pid }),
                    // lldb waits for it by name or path (S22).
                    wait_for: Some(|name| json!({ "request": "attach", "program": name, "waitFor": true })),
                }),
            }],
            runnables: vec![RunnablesContribution {
                language: "swift",
                extensions: vec!["swift"],
                find: std::sync::Arc::new(runnables::find),
            }],
            // Its run configuration template (D-332): Swift Package.
            config_types: vec![
                run::config_type(Some(
                    oxide_render::Icon::from_svg(include_bytes!("../icons/swiftFile.svg"))
                        .expect("our own SVG"),
                )),
                // Xcode workspaces and projects (ADR 0016, D-338).
                run::xcode_config_type(Some(
                    oxide_render::Icon::from_svg(include_bytes!("../icons/xcodeproj.svg"))
                        .expect("our own SVG"),
                )),
            ],
            project_templates: templates::all(),
            ..Default::default()
        }
    }
}

/// The toolchain setting as last applied (run configurations and the
/// profile's sync don't see settings; the server's configuration does,
/// whenever they change).
static CHOSEN: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// `name` for a package or project at `root`: the chosen toolchain's, or
/// for Automatic, what `program_for` picks there, else the bare name.
pub fn tool_for(name: &str, root: &Path) -> String {
    let chosen = CHOSEN.read().map(|c| c.clone()).unwrap_or_default();
    if !chosen.is_empty() && chosen != "auto" {
        let all = toolchains::scan(&toolchains::Places::system());
        if let Some(t) = toolchains::find(&all, &chosen) {
            let p = t.bin.join(name);
            if p.is_file() {
                return p.to_string_lossy().into_owned();
            }
        }
    }
    program_for(name, root).unwrap_or_else(|| name.to_string())
}

/// `name` for building against Xcode's SDKs (SwiftUI previews): the
/// chosen toolchain, or with Automatic the selected Xcode's, since a
/// SDK can only be read by the compiler it shipped with (swiftly's 6.2
/// on PATH can't import Xcode 27's Foundation; D-361). Else as
/// [`tool_for`].
pub fn sdk_tool_for(name: &str, root: &Path) -> String {
    let chosen = CHOSEN.read().map(|c| c.clone()).unwrap_or_default();
    if chosen.is_empty() || chosen == "auto" {
        let xcode = toolchains::scan(&toolchains::Places::system())
            .into_iter()
            .find(|t| matches!(t.kind, toolchains::Kind::Xcode { selected: true }))
            .map(|t| t.bin.join(name))
            .filter(|p| p.is_file());
        if let Some(p) = xcode {
            return p.to_string_lossy().into_owned();
        }
    }
    tool_for(name, root)
}

/// The `.swift` file icon (for views that list files themselves: the
/// Xcode view, D-337).
pub fn file_icon() -> oxide_render::Icon {
    static ICON: std::sync::OnceLock<oxide_render::Icon> = std::sync::OnceLock::new();
    ICON.get_or_init(|| {
        oxide_render::Icon::from_svg(include_bytes!("../icons/swiftFile.svg"))
            .expect("bundled icon is valid SVG")
    })
    .clone()
}

fn toolchain_choices(_: Option<&Path>) -> Vec<(String, String)> {
    toolchains::choices(&toolchains::scan(&toolchains::Places::system()))
}

/// `name` (`sourcekit-lsp`, `lldb-dap`, `swift`) from the chosen
/// toolchain: its full path, or the bare name for Automatic (or a
/// toolchain no longer there), found the usual way.
pub fn tool(s: &Settings, name: &str) -> String {
    let id = s.text(TOOLCHAIN);
    if id != "auto" {
        let all = toolchains::scan(&toolchains::Places::system());
        if let Some(t) = toolchains::find(&all, &id) {
            let p = t.bin.join(name);
            if p.is_file() {
                return p.to_string_lossy().into_owned();
            }
        }
    }
    name.to_string()
}

/// The chosen toolchain's sourcekit-lsp (Automatic keeps the bare name,
/// which `program_for` resolves per project).
fn configure(s: &Settings, server: &mut LanguageServer) {
    if let Ok(mut c) = CHOSEN.write() {
        *c = s.text(TOOLCHAIN);
    }
    server.command = tool(s, "sourcekit-lsp");
}

/// Automatic, per project: a `.swift-version` above the root goes
/// through swiftly's proxy (it reads the file); otherwise the program on
/// the PATH, else swiftly's, else xcode-select's Xcode's.
fn program_for(command: &str, root: &Path) -> Option<String> {
    if Path::new(command).is_absolute() {
        return None;
    }
    let places = toolchains::Places::system();
    let swiftly = places.swiftly_bin().map(|b| b.join(command));
    if toolchains::swift_version_file(root).is_some()
        && let Some(p) = swiftly.as_ref().filter(|p| p.is_file())
    {
        return Some(p.to_string_lossy().into_owned());
    }
    if oxide_workbench::agents::find_program(command).is_some() {
        return None;
    }
    if let Some(p) = swiftly.filter(|p| p.is_file()) {
        return Some(p.to_string_lossy().into_owned());
    }
    toolchains::scan(&places)
        .into_iter()
        .find(|t| matches!(t.kind, toolchains::Kind::Xcode { selected: true }))
        .map(|t| t.bin.join(command))
        .filter(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

/// sourcekit-lsp's root for a file: the package (`Package.swift`, the
/// outermost one: a package's local packages are its dependencies), else
/// a folder with a build server or compile database or an Xcode project,
/// else the repository.
pub fn project_root(file: &Path) -> Option<PathBuf> {
    let mut package = None;
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d.join("Package.swift").is_file() {
            package = Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    if package.is_some() {
        return package;
    }
    let mut dir = file.parent();
    while let Some(d) = dir {
        let marked = [
            "buildServer.json",
            "compile_commands.json",
            ".sourcekit-lsp",
        ]
        .iter()
        .any(|m| d.join(m).exists())
            || std::fs::read_dir(d)
                .into_iter()
                .flatten()
                .flatten()
                .any(|e| {
                    e.path()
                        .extension()
                        .is_some_and(|x| x == "xcodeproj" || x == "xcworkspace")
                });
        if marked {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    repository_root(file)
}

/// sourcekit-lsp's semantic tokens: LSP's standard types; its own
/// `identifier` keeps the grammar's colour.
fn semantic_capture(ty: &str, modifiers: &[&str]) -> Option<&'static str> {
    match ty {
        "identifier" => None,
        "actor" => Some("type"),
        _ => standard_semantic_capture(ty, modifiers),
    }
}

/// Blocks that get sticky headers and fold: declarations, then control
/// flow, closures and macro blocks (`#Preview { … }`).
const SCOPES: &[&str] = &[
    "class_declaration",
    "protocol_declaration",
    "function_declaration",
    "init_declaration",
    "deinit_declaration",
    "subscript_declaration",
    "computed_property",
    "if_statement",
    "guard_statement",
    "for_statement",
    "while_statement",
    "repeat_while_statement",
    "switch_statement",
    "do_statement",
    "lambda_literal",
    "macro_invocation",
];

/// Structure and breadcrumbs, each with a label suffix.
const SYMBOLS: &[(&str, &str)] = &[
    ("class_declaration", ""),
    ("protocol_declaration", ""),
    ("function_declaration", "()"),
    ("protocol_function_declaration", "()"),
    ("init_declaration", "()"),
    ("deinit_declaration", ""),
    ("subscript_declaration", ""),
    ("property_declaration", ""),
    ("protocol_property_declaration", ""),
    ("enum_entry", ""),
    ("typealias_declaration", ""),
    ("macro_invocation", ""),
];

/// Where properties and macro uses are locals, not Structure's.
const LOCAL_SCOPES: &[&str] = &[
    "function_body",
    "computed_property",
    "computed_getter",
    "computed_setter",
    "lambda_literal",
    "if_statement",
    "guard_statement",
    "for_statement",
    "while_statement",
    "repeat_while_statement",
    "switch_statement",
    "do_statement",
];

pub(crate) fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("Swift", tree_sitter_swift::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(SCOPES)
            .with_folds(&["multiline_comment"], &["import_declaration", "comment"])
            .with_doc_comments(&["///"])
            .with_doc_block_comments(&[("/**", "*/")])
            .with_symbols(SYMBOLS)
            .with_kind_fields(&[(
                "class_declaration",
                "declaration_kind",
                &["class", "struct", "enum", "extension", "actor"],
            )])
            .with_locals(&["property_declaration", "macro_invocation"], LOCAL_SCOPES),
    )
}

/// IntelliJ's node icons for a symbol (see icons/README.md): its kind,
/// a `class_declaration`'s being its `declaration_kind`.
fn symbol_icon(kind: &str, parent_kind: Option<&str>) -> Option<oxide_render::Icon> {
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
    let member = parent_kind.is_some();
    Some(match kind {
        "class" | "actor" | "typealias_declaration" => icon!("class.svg"),
        "struct" => icon!("record.svg"),
        "enum" => icon!("enum.svg"),
        "extension" => icon!("extension.svg"),
        "protocol_declaration" => icon!("interface.svg"),
        "function_declaration" | "protocol_function_declaration" if member => {
            icon!("method.svg")
        }
        "function_declaration" => icon!("function.svg"),
        "init_declaration" | "deinit_declaration" | "subscript_declaration" => {
            icon!("method.svg")
        }
        "property_declaration" | "protocol_property_declaration" if member => {
            icon!("property.svg")
        }
        "property_declaration" => icon!("variable.svg"),
        "enum_entry" => icon!("constant.svg"),
        "macro_invocation" => icon!("annotation.svg"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    /// A name no other test run uses at the same time.
    fn unique() -> u128 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    }

    const SAMPLE: &str = r#"import SwiftUI

/// A card.
@MainActor
public struct Card: View {
    @State private var count = 0
    let title: String
    var body: some View {
        VStack(alignment: .leading) {
            Text("Count \(count)")
            Button("Add") { count += 1 }
        }
    }
    func bump(by n: Int = 1) async throws -> Int {
        let local = n
        return local
    }
}
enum Kind { case a, b(Int) }
extension Card: Equatable {}
protocol Named { var name: String { get } }
#Preview("Card") {
    @Previewable @State var on = true
    Card(title: "x")
}
"#;

    fn doc(text: &str) -> (Rope, SyntaxDoc) {
        let rope = Rope::from_str(text);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::default(), &rope);
        (rope, doc)
    }

    /// (text, capture) for each span on `row` of `src`.
    fn spans(src: &str, row: usize) -> Vec<(String, String)> {
        let (rope, doc) = doc(src);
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

    fn capture_of(src: &str, row: usize, text: &str) -> String {
        spans(src, row)
            .into_iter()
            .find(|(t, _)| t == text)
            .map(|(_, c)| c)
            .unwrap_or_else(|| panic!("no span {text:?} on row {row}: {:?}", spans(src, row)))
    }

    #[test]
    fn highlights_as_intellij() {
        let src = SAMPLE;
        let row = |needle: &str| src.lines().position(|l| l.contains(needle)).unwrap();
        assert_eq!(
            capture_of(src, row("/// A card"), "/// A card."),
            "comment.documentation"
        );
        assert_eq!(
            capture_of(src, row("@MainActor"), "@MainActor"),
            "attribute"
        );
        assert_eq!(capture_of(src, row("public struct"), "public"), "keyword");
        assert_eq!(capture_of(src, row("public struct"), "struct"), "keyword");
        assert_eq!(capture_of(src, row("public struct"), "Card"), "type");
        assert_eq!(capture_of(src, row("@State"), "@State"), "attribute");
        assert_eq!(capture_of(src, row("@State"), "count"), "property");
        assert_eq!(capture_of(src, row("@State"), "0"), "number");
        assert_eq!(capture_of(src, row("VStack("), "VStack"), "type");
        assert_eq!(capture_of(src, row("VStack("), "alignment"), "label");
        assert_eq!(capture_of(src, row("VStack("), "leading"), "property");
        assert_eq!(
            capture_of(src, row("Text(\"Count"), "\\("),
            "punctuation.special"
        );
        assert_eq!(capture_of(src, row("func bump"), "bump"), "function");
        assert_eq!(capture_of(src, row("func bump"), "async"), "keyword");
        assert_eq!(
            capture_of(src, row("func bump"), "by"),
            "variable.parameter"
        );
        assert_eq!(
            capture_of(src, row("#Preview"), "#Preview"),
            "function.macro"
        );
        assert_eq!(capture_of(src, row("case a"), "a"), "constant");
    }

    #[test]
    fn grammar_and_queries_load() {
        for g in Swift.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    #[test]
    fn structure_has_types_members_and_previews_not_locals() {
        let (rope, doc) = doc(SAMPLE);
        let top: Vec<(String, &str)> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| (s.label, s.kind))
            .collect();
        assert_eq!(
            top,
            [
                ("Card".into(), "struct"),
                ("Kind".into(), "enum"),
                ("Card".into(), "extension"),
                ("Named".into(), "protocol_declaration"),
                ("#Preview(\"Card\")".into(), "macro_invocation"),
            ]
        );
        let card = doc.symbol_children(&rope, None)[0].start;
        let members: Vec<String> = doc
            .symbol_children(&rope, Some(card))
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(members, ["count", "title", "body", "bump()"]);
        // A local `let` is no symbol; its path is the method's.
        let at = SAMPLE.find("local = n").unwrap();
        let path: Vec<String> = doc
            .symbols_at(&rope, at)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(path, ["Card", "bump()"]);
        let bump = &doc.symbols_at(&rope, at)[1];
        assert_eq!(bump.parent_kind, Some("struct"));
        assert!(symbol_icon("struct", None).is_some());
        assert!(symbol_icon(bump.kind, bump.parent_kind).is_some());
    }

    #[test]
    fn roots_at_the_outermost_package() {
        let root = std::env::temp_dir().join(format!("oxide-swift-root-{}", unique()));
        let _ = std::fs::remove_dir_all(&root);
        let local = root.join("App/LocalPackages/Kit");
        std::fs::create_dir_all(local.join("Sources/Kit")).unwrap();
        std::fs::write(root.join("App/Package.swift"), "").unwrap();
        std::fs::write(local.join("Package.swift"), "").unwrap();
        assert_eq!(
            project_root(&local.join("Sources/Kit/Kit.swift")),
            Some(root.join("App"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }
}

/// Swift's hierarchy finder (D-496): up by what a type inherits from and
/// conforms to, then a member by name; down by implementations.
fn hierarchy() -> oxide_workbench::language::HierarchyContribution {
    oxide_workbench::language::HierarchyContribution::from_query(
        vec!["swift"],
        tree_sitter_swift::LANGUAGE.into(),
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

    const fn candidate(what: &'static str) -> HierarchyKind {
        Implementing {
            what,
            certain: false,
        }
    }

    #[test]
    fn protocols_classes_structs_and_extensions() {
        let src = "\
protocol Named: AnyObject {
    func name() -> String
    var label: String { get }
}

class Base: NSObject, Named {
    func name() -> String { \"b\" }
    override func copy() -> Any { self }
    var label: String { \"\" }
}

final class Square: Base {
    override func name() -> String { \"s\" }
}

struct P: Named, Mod.Hashable {
    func name() -> String { \"p\" }
}

extension Square: CustomStringConvertible {
    var description: String { \"\" }
}
";
        let s = |x: &str| x.to_string();
        let base = vec![s("NSObject"), s("Named")];
        assert_eq!(
            found(src),
            vec![
                (0, s("Named"), Interface, vec![s("AnyObject")]),
                (
                    1,
                    s("name"),
                    Member {
                        provided: false,
                        what: "method"
                    },
                    vec![s("AnyObject")]
                ),
                (
                    2,
                    s("label"),
                    Member {
                        provided: false,
                        what: "property"
                    },
                    vec![s("AnyObject")]
                ),
                (5, s("Base"), Type, base.clone()),
                (6, s("name"), candidate("method"), base.clone()),
                (
                    6,
                    s("name"),
                    Member {
                        provided: true,
                        what: "method"
                    },
                    base.clone()
                ),
                (
                    7,
                    s("copy"),
                    Implementing {
                        what: "method",
                        certain: true
                    },
                    base.clone()
                ),
                (
                    7,
                    s("copy"),
                    Member {
                        provided: true,
                        what: "method"
                    },
                    base.clone()
                ),
                (8, s("label"), candidate("property"), base.clone()),
                (11, s("Square"), Type, vec![s("Base")]),
                (
                    12,
                    s("name"),
                    Implementing {
                        what: "method",
                        certain: true
                    },
                    vec![s("Base")]
                ),
                (
                    12,
                    s("name"),
                    Member {
                        provided: true,
                        what: "method"
                    },
                    vec![s("Base")]
                ),
                (15, s("P"), Type, vec![s("Named"), s("Hashable")]),
                (
                    16,
                    s("name"),
                    candidate("method"),
                    vec![s("Named"), s("Hashable")]
                ),
                (
                    20,
                    s("description"),
                    candidate("property"),
                    vec![s("CustomStringConvertible")]
                ),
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
        if_else: "if $c {\n$i$u$t\n$i} else {\n$i$u$e\n$i}",
        return_stmt: "return $x",
        assign_stmt: "$v = $x",
        ternary: Some("$c ? $a : $b"),
    };

/// Surround With's templates (⌥⌘T, D-512).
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
            title: "while",
            head: "while $0 {",
            tail: "}",
        },
        T {
            title: "repeat / while",
            head: "repeat {",
            tail: "} while $0",
        },
        T {
            title: "for",
            head: "for $0 in  {",
            tail: "}",
        },
        T {
            title: "do / catch",
            head: "do {",
            tail: "} catch {\n$0}",
        },
    ]
};

/// The language's own intentions (D-512).
fn intentions() -> Vec<oxide_workbench::language::IntentionContribution> {
    let lang: oxide_syntax::tree_sitter::Language = tree_sitter_swift::LANGUAGE.into();
    vec![oxide_workbench::language::IntentionContribution {
        extensions: vec!["swift"],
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
    fn swift_intentions() {
        let src = "func f() -> Int {\n    i|f a > b {\n        return 1\n    } else {\n        return 2\n    }\n}\n";
        assert_eq!(
            one("invert-if", src),
            "func f() -> Int {\n    if a <= b {\n        return 2\n    } else {\n        return 1\n    }\n}\n"
        );
        assert_eq!(
            one("if-to-ternary", src),
            "func f() -> Int {\n    return a > b ? 1 : 2\n}\n"
        );
        assert_eq!(
            one("invert-ternary", "let y = a > b |? a : b"),
            "let y = a <= b ? b : a"
        );
        assert_eq!(one("flip-binary", "let y = a <| b"), "let y = b > a");
        assert_eq!(one("de-morgan", "let y = !(a |&& b)"), "let y = !a || !b");
        // tree-sitter-swift reads `a < b && c` as `a < (b && c)`: left
        // alone, and negated whole.
        assert!(!ids("let y = a < b |&& c").contains(&"de-morgan"));
        assert!(
            one(
                "invert-if",
                "i|f a < b && c {\n    x()\n} else {\n    y()\n}\n"
            )
            .starts_with("if !(a < b && c) {")
        );
        assert!(
            !ids("i|f a, b {\n    x()\n} else {\n    y()\n}\n").contains(&"invert-if"),
            "two conditions"
        );
        assert!(
            !ids("i|f let x = y {\n    x()\n} else {\n    y()\n}\n").contains(&"invert-if"),
            "if let"
        );
        assert!(
            !ids("func f() {\n    x += c |? 1 : 2\n}\n").contains(&"ternary-to-if"),
            "+="
        );
        let u = found("for x in xs {\n    if x {\n        g|(x)\n    }\n}\n", true);
        assert_eq!(
            (u[0].1.as_str(), u[0].2.as_str()),
            ("Unwrap 'if...'", "for x in xs {\n    g(x)\n}\n")
        );
        assert_eq!(u[1].1, "Remove 'if...'");
        assert_eq!(u[2].1, "Unwrap 'for...'");
    }
}

/// LLDB's `thread continue` for the threads of these ids (S22), from its
/// `thread list` (`thread #2: tid = 0x7b942ad, …`): their indexes.
fn lldb_continue(listing: &str, tids: &[i64]) -> Option<String> {
    let idxs: Vec<String> = listing
        .lines()
        .filter_map(|l| {
            let l = l.trim_start_matches(['*', ' ']);
            let rest = l.strip_prefix("thread #")?;
            let (index, rest) = rest.split_once(':')?;
            let hex = rest.trim().strip_prefix("tid = 0x")?;
            let hex: String = hex.chars().take_while(|c| c.is_ascii_hexdigit()).collect();
            let tid = i64::from_str_radix(&hex, 16).ok()?;
            tids.contains(&tid).then(|| index.trim().to_string())
        })
        .collect();
    (!idxs.is_empty()).then(|| format!("`thread continue {}", idxs.join(" ")))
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
