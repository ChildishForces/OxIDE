//! The Rust Language Profile (D-070, D-075): RustRover's Rust support as
//! contributions. Detects Cargo projects and adds:
//! - highlighting for `.rs` (the interim line highlighter until tree-sitter,
//!   D-072);
//! - rust-analyzer as the language server, rooted at the Cargo workspace;
//! - a **Cargo** tool window (packages and targets) on the right;
//! - **Cargo sync**: `cargo metadata` on a worker thread, automatically on
//!   start and on demand (Sync Cargo Project).

pub mod highlight;
pub mod run;

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Instant;

use oxide_editor::Highlighter;
use oxide_ui::Waker;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, scroll_view};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_workbench::profile::{
    BackgroundTask, Contributions, FileIcon, GrammarContribution, LanguageProfile, LanguageServer,
    TaskProgress, standard_semantic_capture,
};

/// A bundled icon (our own SVGs: parsing can't fail at run time).
fn icon(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}
use oxide_workbench::{Anchor, ToolWindow};
use serde_json::json;

/// RustRover's "Refresh Cargo Project".
pub const SYNC: Action = Action::new("cargo.sync");

pub struct RustProfile;

impl LanguageProfile for RustProfile {
    fn id(&self) -> &'static str {
        "rust"
    }

    fn name(&self) -> &'static str {
        "Rust"
    }

    fn detect(&self, root: &Path) -> bool {
        root.join("Cargo.toml").is_file()
    }

    /// A file opens its Cargo workspace (RustRover does the same).
    fn project_root(&self, file: &Path) -> Option<PathBuf> {
        cargo_root(file)
    }

    fn activate(&self, root: &Path) -> Contributions {
        let list: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let slot = list.clone();
        Contributions {
            grammars: vec![
                GrammarContribution {
                    names: vec!["rust", "rs"],
                    extensions: vec!["rs"],
                    make: rust_grammar,
                },
                // rustdoc is Markdown. Until a profile-independent home
                // for common languages exists, the Rust profile brings
                // Markdown (doc comments, README.md) (D-080).
                GrammarContribution {
                    names: vec!["markdown", "md"],
                    extensions: vec!["md"],
                    make: markdown_grammar,
                },
                GrammarContribution {
                    names: vec!["markdown_inline"],
                    extensions: vec![],
                    make: markdown_inline_grammar,
                },
            ],
            highlighters: Vec::new(),
            // Cargo's build output.
            excluded_dirs: vec!["target"],
            // intellij-rust's New UI icons (MIT; see icons/README.md).
            // ▶ in the gutter on mains and tests (D-142).
            run_markers: vec![(vec!["rs"], Box::new(run::markers))],
            file_icons: vec![
                FileIcon {
                    names: vec!["Cargo.toml"],
                    extensions: vec![],
                    icon: icon(include_bytes!("../icons/cargo.svg")),
                },
                FileIcon {
                    names: vec!["Cargo.lock"],
                    extensions: vec![],
                    icon: icon(include_bytes!("../icons/cargoLock.svg")),
                },
                FileIcon {
                    names: vec![],
                    extensions: vec!["rs"],
                    icon: icon(include_bytes!("../icons/rustFile.svg")),
                },
            ],
            language_servers: vec![LanguageServer {
                language_id: "rust",
                extensions: vec!["rs"],
                command: "rust-analyzer".into(),
                settings: json!({
                    "cachePriming": { "enable": true },
                    // Clippy after every save, autosaves included (D-125,
                    // Chris's choice); results are pushed per file.
                    "checkOnSave": true,
                    "check": { "command": "clippy" },
                    "diagnostics": { "experimental": { "enable": false } },
                    // Search Everywhere's Symbols tab wants functions too,
                    // not only types (D-081).
                    "workspace": { "symbol": { "search": { "kind": "all_symbols" } } },
                    // Inlay hints as RustRover shows them (D-101): types,
                    // parameter names and chains; no `// fn name` after
                    // long blocks' closing braces.
                    "inlayHints": { "closingBraceHints": { "enable": false } },
                }),
                root_for: cargo_root,
                semantic_capture,
            }],
            tool_windows: vec![ToolWindow {
                id: "cargo".into(),
                title: "Cargo".into(),
                anchor: Anchor::Right,
                icon: Some(icon(include_bytes!("../icons/cargoToolWindow.svg"))),
                stripe_label: "Ca".into(),
                keys: None,
                open: false,
                title_accessory: None,
                content: Box::new(move |tree: &mut WidgetTree, _| {
                    let host = tree.add(Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::percent(1.0),
                            height: Dimension::auto(),
                        },
                        ..Default::default()
                    }));
                    let pad = LengthPercentage::length(10.0);
                    let (_, doc) = scroll_view(
                        tree,
                        host,
                        Style {
                            padding: oxide_ui::kit::taffy::Rect {
                                left: pad,
                                right: pad,
                                top: pad,
                                bottom: pad,
                            },
                            gap: oxide_ui::kit::taffy::Size {
                                width: pad,
                                height: LengthPercentage::length(4.0),
                            },
                            ..Default::default()
                        },
                    );
                    tree.add_child(doc, Label::new("Syncing…").color(theme::TEXT_MUTED));
                    slot.set(Some(doc));
                    host
                }),
            }],
            actions: vec![(SYNC, "Sync Cargo Project".into(), None)],
            tasks: vec![Box::new(CargoSync::new(root.to_path_buf(), list))],
        }
    }
}

/// The nearest enclosing Cargo workspace root of `file`: the outermost
/// directory with a `Cargo.toml` (a workspace's members have their own).
pub fn cargo_root(file: &Path) -> Option<PathBuf> {
    let mut found = None;
    let mut dir = file.parent();
    while let Some(d) = dir {
        let manifest = d.join("Cargo.toml");
        if manifest.is_file() {
            found = Some(d.to_path_buf());
            // A `[workspace]` table ends the search: that's the root.
            if std::fs::read_to_string(&manifest).is_ok_and(|t| t.contains("[workspace]")) {
                break;
            }
        }
        dir = d.parent();
    }
    found
}

/// The highlights query: tree-sitter-rust's, curated for OxIDE (see the
/// header of `queries/highlights.scm`; MIT, licence alongside).
pub const RUST_HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
pub const RUST_INJECTIONS: &str = include_str!("../queries/injections.scm");
const MARKDOWN_INJECTIONS: &str = include_str!("../queries/markdown/injections.scm");

/// rust-analyzer's semantic token types (beyond LSP's standard ones) as
/// highlight captures. Punctuation and operator subtypes keep the
/// grammar's colours.
fn semantic_capture(ty: &str, modifiers: &[&str]) -> Option<&'static str> {
    Some(match ty {
        "builtinType" => "type.builtin",
        "typeAlias" | "union" => "type",
        "lifetime" => "lifetime",
        "label" => "label",
        "selfKeyword" => "variable.builtin",
        "selfTypeKeyword" => "keyword",
        "const" => "constant",
        "static" => "constant.static",
        "boolean" => "boolean",
        "character" => "character",
        "escapeSequence" | "formatSpecifier" => "escape",
        "invalidEscapeSequence" | "unresolvedReference" => "error",
        "attribute" | "builtinAttribute" | "derive" | "deriveHelper" | "toolModule" => "attribute",
        "procMacro" | "macroBang" => "function.macro",
        "variable" | "parameter" if modifiers.contains(&"mutable") => "variable.mutable",
        _ => return standard_semantic_capture(ty, modifiers),
    })
}

/// Blocks that get sticky headers (D-141): items, then control flow and
/// closures, as RustRover's sticky lines.
const RUST_SCOPES: &[&str] = &[
    "mod_item",
    "impl_item",
    "trait_item",
    "function_item",
    "struct_item",
    "enum_item",
    "union_item",
    "macro_definition",
    "if_expression",
    "match_expression",
    "for_expression",
    "while_expression",
    "loop_expression",
    "closure_expression",
];

/// Symbols in breadcrumbs (D-143), with a suffix for each label.
const RUST_SYMBOLS: &[(&str, &str)] = &[
    ("mod_item", ""),
    ("impl_item", ""),
    ("trait_item", ""),
    ("function_item", "()"),
    ("function_signature_item", "()"),
    ("struct_item", ""),
    ("enum_item", ""),
    ("union_item", ""),
    ("macro_definition", "!"),
];

fn rust_grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("Rust", tree_sitter_rust::LANGUAGE.into(), RUST_HIGHLIGHTS)?
            .with_injections(RUST_INJECTIONS)?
            .with_scopes(RUST_SCOPES)
            .with_symbols(RUST_SYMBOLS),
    )
}

fn markdown_grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new(
        "markdown",
        tree_sitter_md::LANGUAGE.into(),
        tree_sitter_md::HIGHLIGHT_QUERY_BLOCK,
    )?
    .with_injections(MARKDOWN_INJECTIONS)
}

fn markdown_inline_grammar() -> Result<oxide_syntax::Grammar, String> {
    oxide_syntax::Grammar::new(
        "markdown_inline",
        tree_sitter_md::INLINE_LANGUAGE.into(),
        tree_sitter_md::HIGHLIGHT_QUERY_INLINE,
    )
}

/// The interim line highlighter (kept for the editor spike).
pub fn rust_highlighter() -> Highlighter {
    Box::new(highlight::rust_like)
}

/// A package from `cargo metadata`.
#[derive(Clone, Debug, PartialEq)]
pub struct Package {
    pub name: String,
    pub version: String,
    /// `(kind, name)`, e.g. `("bin", "oxide")`.
    pub targets: Vec<(String, String)>,
}

/// Parse `cargo metadata --format-version 1 --no-deps` output: the
/// workspace members, sorted by name.
pub fn parse_metadata(json: &str) -> Result<Vec<Package>, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let mut packages: Vec<Package> = v["packages"]
        .as_array()
        .ok_or("no packages in cargo metadata")?
        .iter()
        .map(|p| Package {
            name: p["name"].as_str().unwrap_or("?").to_string(),
            version: p["version"].as_str().unwrap_or("").to_string(),
            targets: p["targets"]
                .as_array()
                .map(|ts| {
                    ts.iter()
                        .map(|t| {
                            let kind = t["kind"]
                                .as_array()
                                .and_then(|k| k.first())
                                .and_then(|k| k.as_str())
                                .unwrap_or("");
                            (
                                kind.to_string(),
                                t["name"].as_str().unwrap_or("").to_string(),
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
        })
        .collect();
    packages.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(packages)
}

type SyncResult = (Result<Vec<Package>, String>, f32);

/// Runs `cargo metadata` off the UI thread and fills the Cargo tool window.
struct CargoSync {
    root: PathBuf,
    list: Rc<Cell<Option<WidgetId>>>,
    rx: Option<Receiver<SyncResult>>,
}

impl CargoSync {
    fn new(root: PathBuf, list: Rc<Cell<Option<WidgetId>>>) -> Self {
        Self {
            root,
            list,
            rx: None,
        }
    }

    fn spawn(&mut self, waker: Waker) {
        let (tx, rx) = channel();
        let root = self.root.clone();
        std::thread::Builder::new()
            .name("cargo-metadata".into())
            .spawn(move || {
                let t = Instant::now();
                let out = std::process::Command::new("cargo")
                    .args(["metadata", "--format-version", "1", "--no-deps"])
                    .current_dir(&root)
                    .output();
                let result = match out {
                    Ok(o) if o.status.success() => {
                        parse_metadata(&String::from_utf8_lossy(&o.stdout))
                    }
                    Ok(o) => Err(String::from_utf8_lossy(&o.stderr)
                        .lines()
                        .next()
                        .unwrap_or("cargo metadata failed")
                        .to_string()),
                    Err(e) => Err(format!("can't run cargo: {e}")),
                };
                let _ = tx.send((result, t.elapsed().as_secs_f32() * 1000.0));
                waker.wake();
            })
            .expect("spawn cargo-metadata");
        self.rx = Some(rx);
    }
}

impl BackgroundTask for CargoSync {
    fn start(&mut self, waker: Waker) {
        self.spawn(waker);
    }

    fn poll(&mut self, tree: &mut WidgetTree) -> Option<String> {
        let (result, ms) = self.rx.as_ref()?.try_recv().ok()?;
        self.rx = None;
        let list = self.list.get()?;
        for c in tree.children(list).to_vec() {
            tree.remove(c);
        }
        match result {
            Ok(packages) => {
                for p in &packages {
                    tree.add_child(list, Label::new(format!("{}  {}", p.name, p.version)));
                    for (kind, name) in &p.targets {
                        tree.add_child(
                            list,
                            Label::new(format!("    {kind}: {name}"))
                                .color(theme::TEXT_MUTED)
                                .size(12.0),
                        );
                    }
                }
                let n = packages.len();
                Some(format!(
                    "Cargo: {n} package{} synced ({ms:.0} ms)",
                    if n == 1 { "" } else { "s" }
                ))
            }
            Err(e) => {
                tree.add_child(
                    list,
                    Label::new(format!("Cargo sync failed: {e}")).color(theme::TEXT_MUTED),
                );
                Some("Cargo sync failed".into())
            }
        }
    }

    fn progress(&self) -> Option<TaskProgress> {
        self.rx.is_some().then(|| TaskProgress {
            title: "Syncing Cargo project".into(),
            detail: Some("cargo metadata".into()),
            fraction: None,
        })
    }

    /// A manifest changed: sync again, as RustRover does by default for
    /// external changes. Not on `Cargo.lock`: `cargo metadata` writes it.
    fn files_changed(&mut self, paths: &[PathBuf], waker: &Waker) {
        if paths
            .iter()
            .any(|p| p.file_name().is_some_and(|n| n == "Cargo.toml"))
        {
            self.spawn(waker.clone());
        }
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        if *action == SYNC {
            self.spawn(waker.clone());
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_cargo_projects_and_contributes_rust_features() {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/axum-service")
            .canonicalize()
            .unwrap();
        assert!(RustProfile.detect(&fixture));
        assert!(
            !RustProfile.detect(&fixture.join("src")),
            "no Cargo.toml there"
        );
        let c = RustProfile.activate(&fixture);
        assert_eq!(c.language_servers[0].command, "rust-analyzer");
        assert_eq!(
            (c.language_servers[0].root_for)(&fixture.join("src/main.rs")).unwrap(),
            fixture
        );
        assert_eq!(c.tool_windows[0].anchor, Anchor::Right);
        assert!(c.grammars[0].extensions.contains(&"rs"));
        let g = (c.grammars[0].make)().expect("the Rust grammar and query load");
        assert!(g.capture_names().contains(&"keyword"));
        assert!(RUST_HIGHLIGHTS.contains("(field_identifier) @property"));
    }

    #[test]
    fn cargo_root_stops_at_the_workspace() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/axum-service")
            .canonicalize()
            .unwrap();
        // The fixture declares its own `[workspace]`, so OxIDE's root (which
        // also has a Cargo.toml further up) isn't chosen.
        assert_eq!(cargo_root(&root.join("src/routes/todos.rs")), Some(root));
    }

    #[test]
    fn parses_cargo_metadata() {
        let json = r#"{"packages":[
            {"name":"zeta","version":"0.1.0","targets":[{"kind":["lib"],"name":"zeta"}]},
            {"name":"axum-service","version":"0.1.0","targets":[{"kind":["bin"],"name":"axum-service"}]}
        ]}"#;
        let p = parse_metadata(json).unwrap();
        assert_eq!(p[0].name, "axum-service", "sorted");
        assert_eq!(
            p[0].targets,
            [("bin".to_string(), "axum-service".to_string())]
        );
        assert!(parse_metadata("not json").is_err());
    }
}

#[cfg(test)]
mod highlight_tests {
    use super::*;
    use oxide_syntax::SyntaxDoc;

    /// Breadcrumb symbols (D-143): named items by name (functions with
    /// `()`), an `impl` by its header.
    #[test]
    fn symbols_around_a_position_for_breadcrumbs() {
        let src = "mod api {\n    impl<T> Display for Thing<T> where T: Clone {\n        fn fmt(&self) {\n            let x = 1;\n        }\n    }\n}\n";
        let rope = oxide_syntax::Rope::from_str(src);
        let doc = SyntaxDoc::new(
            std::sync::Arc::new(rust_grammar().unwrap()),
            &oxide_syntax::Languages::none(),
            &rope,
        );
        let at = src.find("x = 1").unwrap();
        assert_eq!(
            doc.symbols_at(&rope, at),
            [
                ("api".to_string(), 0),
                ("impl<T> Display for Thing<T>".to_string(), 1),
                ("fmt()".to_string(), 2)
            ]
        );
        assert!(
            doc.symbols_at(&rope, src.len()).is_empty(),
            "outside everything"
        );
    }

    /// Sticky header scopes (D-141): the blocks around a line, outermost
    /// first, by their first and last lines; one-line blocks left out.
    #[test]
    fn scopes_around_a_line_for_sticky_headers() {
        let src = "impl Foo {\n    #[inline]\n    fn bar(&self) {\n        if self.x {\n            a();\n        }\n        let f = |y| y + 1;\n    }\n}\n";
        let rope = oxide_syntax::Rope::from_str(src);
        let doc = SyntaxDoc::new(
            std::sync::Arc::new(rust_grammar().unwrap()),
            &oxide_syntax::Languages::none(),
            &rope,
        );
        assert_eq!(doc.scopes_at(&rope, 4), [(0, 8), (2, 7), (3, 5)]);
        // A blank-ish line in the fn body, and the closure on one line.
        assert_eq!(doc.scopes_at(&rope, 6), [(0, 8), (2, 7)]);
        // The attribute isn't part of the fn: the header is the `fn` line.
        assert_eq!(doc.scopes_at(&rope, 1), [(0, 8)]);
    }

    /// (text, capture) for each span on `row` of `src`.
    fn spans(src: &str, row: usize) -> Vec<(String, String)> {
        let rope = oxide_syntax::Rope::from_str(src);
        let doc = SyntaxDoc::new(
            std::sync::Arc::new(rust_grammar().unwrap()),
            &oxide_syntax::Languages::none(),
            &rope,
        );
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

    /// The profile's grammars, found by name as the workbench finds them.
    fn languages() -> oxide_syntax::Languages {
        let grammars: Vec<_> = RustProfile
            .activate(std::path::Path::new("."))
            .grammars
            .into_iter()
            .map(|g| (g.names, std::sync::Arc::new((g.make)().unwrap())))
            .collect();
        oxide_syntax::Languages::new(move |name| {
            grammars
                .iter()
                .find(|(names, _)| names.contains(&name))
                .map(|(_, g)| g.clone())
        })
    }

    #[test]
    fn doc_comments_are_markdown_through_the_profile() {
        let src = "/// Returns **all** items, see [`Todo`].
///
/// ```
/// let n = list().len();
/// ```
fn list() -> Vec<Todo> { vec![] }
";
        let rope = oxide_syntax::Rope::from_str(src);
        let langs = languages();
        let rust = langs.get("rust").unwrap();
        let doc = SyntaxDoc::new(rust, &langs, &rope);
        let names: Vec<_> = doc.injections().iter().map(|i| i.grammar.name).collect();
        assert!(
            names.contains(&"markdown") && names.contains(&"markdown_inline"),
            "{names:?}"
        );
        let layers = doc.highlight_layers(&rope, 0..1);
        let line = rope.line(0).to_string();
        let captured: Vec<(String, String)> = layers
            .iter()
            .flat_map(|l| {
                let n = l.grammar.capture_names();
                l.rows[0]
                    .iter()
                    .map(|s| {
                        (
                            line[s.bytes.clone()].to_string(),
                            n[s.capture as usize].to_string(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        assert!(
            captured.contains(&("all".into(), "text.strong".into())),
            "{captured:?}"
        );
        assert!(
            captured
                .iter()
                .any(|(t, c)| t.contains("Todo") && c == "text.literal"),
            "{captured:?}"
        );
    }

    #[test]
    fn the_curated_query_colours_like_intellij() {
        let src =
            "/// Docs\nfn f(s: &S) {\n    s.items.read().unwrap();\n    let x = MAX_LEN;\n}\n";
        let l2 = spans(src, 2);
        assert!(
            l2.contains(&("items".into(), "property".into())),
            "a field: {l2:?}"
        );
        assert!(
            l2.contains(&("read".into(), "function.method".into())),
            "a method call: {l2:?}"
        );
        assert!(
            l2.contains(&("unwrap".into(), "function.method".into())),
            "{l2:?}"
        );
        let l0 = spans(src, 0);
        assert!(
            l0.iter().any(|(_, c)| c == "comment.documentation"),
            "doc comment: {l0:?}"
        );
        let l3 = spans(src, 3);
        assert!(
            l3.contains(&("MAX_LEN".into(), "constant".into())),
            "{l3:?}"
        );
    }
}
