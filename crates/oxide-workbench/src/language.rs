//! Languages (ADR 0006, D-144): what the IDE knows about a language,
//! separate from the tooling a profile brings. A language contributes its
//! grammar and queries, file icons, symbols and scopes (through the
//! grammar), its language server, and where in a file something can be run.
//! Every installed language is active in every project; profiles
//! (`crate::profile`) are picked per project and add a build tool's
//! features on top: they tune a language's server and turn its runnables
//! into commands.
//!
//! The platform never names a language: languages live in
//! `oxide-lang-<name>` crates, tooling in `oxide-profile-<name>` crates.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::Highlighter;

use crate::profile::{RunMarker, RunMarkers};
use crate::run_configs::ConfigType;

/// A language: knows its files and contributes features for them.
pub trait Language {
    /// Stable id, e.g. `"rust"`; profiles refer to it (`Runner::language`,
    /// `Contributions::server_settings`).
    fn id(&self) -> &'static str;
    /// Shown to the user, e.g. `"Rust"`.
    fn name(&self) -> &'static str;
    fn contributions(&self) -> LanguageContributions;
}

/// File extensions (without the dot) and the highlighter for them.
pub type HighlighterContribution = (Vec<&'static str>, fn() -> Highlighter);

/// A tree-sitter grammar for some file extensions (D-077). `make` loads it
/// (compiling its queries) the first time a matching file opens or another
/// grammar injects it.
pub struct GrammarContribution {
    /// Language names it answers to in injections (D-080), e.g.
    /// `["rust", "rs"]`: an `injection.language` or a Markdown code
    /// block's info string. Matched without case.
    pub names: Vec<&'static str>,
    /// File extensions it highlights (none for grammars only injected).
    pub extensions: Vec<&'static str>,
    pub make: GrammarMaker,
}

/// Makes a grammar (a function for built-in languages; a closure over a
/// plugin's files for plugins, ADR 0018).
pub type GrammarMaker =
    std::sync::Arc<dyn Fn() -> Result<oxide_syntax::Grammar, String> + Send + Sync>;

/// What a language adds to the workbench.
#[derive(Default)]
pub struct LanguageContributions {
    /// tree-sitter grammars (preferred over `highlighters`).
    pub grammars: Vec<GrammarContribution>,
    /// A line-based fallback for languages without a grammar.
    pub highlighters: Vec<HighlighterContribution>,
    /// Icons for the language's source files (D-112).
    pub file_icons: Vec<FileIcon>,
    /// Its language server (D-075); profiles may tune its settings.
    pub language_servers: Vec<LanguageServer>,
    /// Where files of these extensions can be run (D-142).
    pub runnables: Vec<RunnablesContribution>,
    /// Settings it declares, and how they configure its server (D-160).
    pub settings: Vec<crate::settings::SettingDef>,
    pub server_config: Vec<ServerConfig>,
    /// Icons for its grammars' symbols, in breadcrumbs and their popups
    /// (D-145).
    pub symbol_icons: Vec<SymbolIcons>,
    /// Its debug adapter (ADR 0009).
    pub debug_adapters: Vec<DebugAdapter>,
    /// Run configuration templates (types, D-174): how the language's
    /// programs and tests run and debug with its tools, and the
    /// configurations its runnables (the ▶) make.
    pub config_types: Vec<crate::run_configs::ConfigType>,
    /// Its comment syntax (D-251).
    pub comments: Vec<CommentContribution>,
    /// A preview of its files beside their editor (D-316).
    pub previews: Vec<PreviewContribution>,
    /// New Project's templates for the language (D-376).
    pub project_templates: Vec<ProjectTemplate>,
    /// Draws the language's code blocks in documents as pictures (a
    /// diagram language's, D-384).
    pub diagrams: Vec<DiagramContribution>,
    /// Shows its files as an editable table beside their text (CSV, TSV;
    /// D-387).
    pub tables: Vec<TableContribution>,
}

/// A file's rows as a table (D-387): its header (if its first row is
/// one) and the rows under it, each a cell per column. The language reads
/// and writes its text; the workbench edits the table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableText {
    pub header: Option<Vec<String>>,
    pub rows: Vec<Vec<String>>,
}

/// A table language (D-387): the files it reads (by extension), how its
/// text becomes a [`TableText`], and how one is written back in the style
/// of the text it came from (`original`: its separator, quoting, line
/// endings).
#[derive(Clone)]
pub struct TableContribution {
    pub extensions: Vec<&'static str>,
    pub read: fn(text: &str, extension: &str) -> TableText,
    pub write: fn(table: &TableText, original: &str, extension: &str) -> String,
}

/// A diagram language (D-384): the names its code blocks are fenced with
/// (`mermaid`), and how to draw one as SVG in the theme's colours.
#[derive(Clone)]
pub struct DiagramContribution {
    pub names: Vec<&'static str>,
    pub render: fn(source: &str, colors: &DiagramColors) -> Result<String, String>,
}

/// The theme's diagram colours (`#rrggbb`), as pele's colour variables:
/// the theme's `[diagram]` keys, and its document background.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct DiagramColors {
    pub dark: bool,
    pub background: String,
    pub node: String,
    pub node_border: String,
    pub text: String,
    pub line: String,
    pub group: String,
    pub note: String,
    pub note_border: String,
    pub accent: String,
    /// The family for its text (the bundled UI font).
    pub font: String,
}

impl DiagramColors {
    /// From the current theme.
    pub fn current() -> Self {
        use oxide_ui::theme;
        let hex = |t: theme::Token| {
            let c = t.get();
            let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
        };
        Self {
            dark: theme::current().dark,
            background: hex(theme::CODE_BLOCK),
            node: hex(theme::DIAGRAM_NODE),
            node_border: hex(theme::DIAGRAM_NODE_BORDER),
            text: hex(theme::DIAGRAM_TEXT),
            line: hex(theme::DIAGRAM_LINE),
            group: hex(theme::DIAGRAM_GROUP),
            note: hex(theme::DIAGRAM_NOTE),
            note_border: hex(theme::DIAGRAM_NOTE_BORDER),
            accent: hex(theme::DIAGRAM_ACCENT),
            font: "Inter".into(),
        }
    }
}

/// Code blocks coloured by these grammars' languages, as previews colour
/// them (for a host without a workbench: the UI kitchen sink, D-384).
pub fn code_styler(grammars: Vec<GrammarContribution>) -> oxide_ui::kit::widgets::CodeStyler {
    crate::syntax::Syntax::new(grammars).code_styler()
}

/// Every diagram language's code blocks drawn as pictures in the
/// theme's colours at the time (D-384).
pub fn diagram_renderer(
    diagrams: &[DiagramContribution],
) -> oxide_ui::kit::widgets::DiagramRenderer {
    let diagrams = diagrams.to_vec();
    std::rc::Rc::new(move |lang: &str, code: &str| {
        let d = diagrams
            .iter()
            .find(|d| d.names.iter().any(|n| n.eq_ignore_ascii_case(lang)))?;
        Some((d.render)(code, &DiagramColors::current()))
    })
}

/// A kind of new project (D-376): New Project lists them by language.
/// Only files, written into the new folder: no tools run.
#[derive(Clone)]
pub struct ProjectTemplate {
    /// Its group in the list: the language's name ("Rust").
    pub group: &'static str,
    /// What it makes ("Application").
    pub name: &'static str,
    pub description: &'static str,
    /// The files for a project named `name`: paths relative to its folder
    /// (`/`-separated), and their text.
    pub files: fn(name: &str) -> Vec<(String, String)>,
}

/// A preview of a language's files (D-316): their editor tab can show it
/// beside the text, or alone (a view menu at its top right, as
/// IntelliJ's). `to_markup` gives the text to show as the doc renderer's
/// markup (CommonMark, as language servers' hovers): a markup language's
/// own text as it is, another's converted.
pub struct PreviewContribution {
    pub extensions: Vec<&'static str>,
    pub to_markup: fn(&str) -> String,
}

/// A language's debug adapter (ADR 0009, D-167): the program that speaks
/// the Debug Adapter Protocol for it, like its language server.
pub struct DebugAdapter {
    /// The language's id (its configuration types' plans name it).
    pub language: &'static str,
    /// Files whose breakpoints it takes.
    pub extensions: Vec<&'static str>,
    /// `adapterID` in `initialize`.
    pub adapter_id: &'static str,
    /// The executable (a name or a path) from settings.
    pub command: fn(&crate::settings::Settings) -> String,
    /// The language's part of `launch` (merged under the profile's).
    pub launch: fn(&crate::settings::Settings) -> serde_json::Value,
}

/// How settings configure a language server (its command, its settings):
/// applied, in order, over the server as contributed (D-160). Languages
/// and profiles both contribute these.
#[derive(Clone, Copy)]
pub struct ServerConfig {
    /// The server's `language_id`.
    pub language: &'static str,
    pub apply: fn(&crate::settings::Settings, &mut LanguageServer),
}

/// The servers as `settings` configure them.
pub fn configured(
    servers: &[LanguageServer],
    configs: &[ServerConfig],
    settings: &crate::settings::Settings,
) -> Vec<LanguageServer> {
    servers
        .iter()
        .map(|s| {
            let mut s = s.clone();
            let id = s.language_id;
            for c in configs.iter().filter(|c| c.language == id) {
                (c.apply)(settings, &mut s);
            }
            s
        })
        .collect()
}

/// Icons for a grammar's symbols.
pub struct SymbolIcons {
    /// The grammar's name (`oxide_syntax::Grammar::name`).
    pub grammar: &'static str,
    /// The icon for a symbol of node kind `kind` inside a symbol of
    /// `parent_kind` (a function in an `impl` is a method).
    pub icon: fn(kind: &str, parent_kind: Option<&str>) -> Option<oxide_render::Icon>,
}

/// A symbol's icon from the contributions, if its language has one.
pub fn symbol_icon(
    icons: &[SymbolIcons],
    grammar: &str,
    kind: &str,
    parent_kind: Option<&str>,
) -> Option<oxide_render::Icon> {
    icons
        .iter()
        .filter(|i| i.grammar == grammar)
        .find_map(|i| (i.icon)(kind, parent_kind))
}

/// Something in a file that can be run: a ▶ in the gutter once a profile's
/// runner knows how.
#[derive(Clone, Debug, PartialEq)]
pub struct Runnable {
    /// 0-based.
    pub line: usize,
    pub kind: RunnableKind,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RunnableKind {
    /// An entry point (`fn main`) at the top of the file.
    Main,
    /// A test; `path` is its name within the file, after the modules,
    /// classes or groups around it (e.g. `["tests", "adds"]`).
    Test { path: Vec<String> },
    /// A group of tests (a test module or suite), by its path in the file.
    TestGroup { path: Vec<String> },
}

/// Finds a file's runnables from its path and text.
/// Plain text in, so it may run on a worker thread (D-205).
pub type FindRunnables = std::sync::Arc<dyn Fn(&Path, &str) -> Vec<Runnable> + Send + Sync>;

pub struct RunnablesContribution {
    /// The language's id, matched with configuration types' runnables.
    pub language: &'static str,
    pub extensions: Vec<&'static str>,
    pub find: FindRunnables,
}

/// A language's comment syntax, for files of `extensions` (D-251): what
/// ⌘/ and ⌥⌘/ write.
#[derive(Clone, Debug)]
pub struct CommentContribution {
    pub extensions: Vec<&'static str>,
    pub line: Option<&'static str>,
    pub block: Option<(&'static str, &'static str)>,
}

/// The comment syntax for `path`'s files, from contributions (none if no
/// language says).
pub fn comment_tokens(
    comments: &[CommentContribution],
    path: &Path,
) -> oxide_editor::CommentTokens {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    comments
        .iter()
        .find(|c| c.extensions.contains(&ext))
        .map(|c| oxide_editor::CommentTokens {
            line: c.line.map(str::to_string),
            block: c.block.map(|(a, b)| (a.to_string(), b.to_string())),
        })
        .unwrap_or_default()
}

/// An icon for files with these exact names or extensions.
#[derive(Clone)]
pub struct FileIcon {
    pub names: Vec<&'static str>,
    pub extensions: Vec<&'static str>,
    pub icon: oxide_render::Icon,
}

/// The contributed icon for a file named `name`, if any: exact names
/// first, then extensions.
pub fn file_icon(icons: &[FileIcon], name: &str) -> Option<oxide_render::Icon> {
    let ext = name.rsplit_once('.').map(|(_, e)| e);
    icons
        .iter()
        .find(|i| i.names.contains(&name))
        .or_else(|| {
            icons
                .iter()
                .find(|i| ext.is_some_and(|e| i.extensions.contains(&e)))
        })
        .map(|i| i.icon.clone())
}

/// A language server a language provides.
#[derive(Clone)]
pub struct LanguageServer {
    /// LSP `languageId`, e.g. `"rust"`; profiles tune it by this.
    pub language_id: &'static str,
    pub extensions: Vec<&'static str>,
    /// Extensions whose documents have another `languageId` than
    /// `language_id` (`("scss", "scss")` on the CSS server; D-330).
    pub document_languages: Vec<(&'static str, &'static str)>,
    /// Folders under the home folder where `command` is often installed,
    /// searched after PATH and the agents' program folders (D-330).
    pub home_dirs: Vec<&'static str>,
    /// The program for a server rooted at a folder, when that folder
    /// chooses it rather than settings alone (a project's toolchain:
    /// Swift's `.swift-version`; D-331). Given `command` and the root;
    /// `None` keeps `command`.
    pub program_for: Option<fn(&str, &Path) -> Option<String>>,
    /// The program and its arguments for a server rooted at a folder, when
    /// the folder chooses both (D-370: a project's own TypeScript 7 is its
    /// own server, `tsc --lsp --stdio`); `None` from it: `program_for`,
    /// then `command`, as usual. Before `program_for`.
    pub launch_for: Option<LaunchFor>,
    /// Executable, e.g. `"rust-analyzer"`.
    pub command: String,
    /// Its arguments (a Node server's `--stdio`; D-329).
    pub args: Vec<&'static str>,
    /// The npm package that has `command`, to run it with `npx` when it
    /// isn't installed (as agents are, D-259; D-329).
    pub npx_package: Option<&'static str>,
    /// `initializationOptions`, when the server wants other than its
    /// settings there (D-329).
    pub init_options: Option<serde_json::Value>,
    /// It tells when it's done loading (rust-analyzer's `serverStatus`);
    /// else it's ready once initialized (D-329).
    pub reports_status: bool,
    /// The language's defaults; profiles' `server_settings` merge over
    /// them ([`tune_servers`]).
    pub settings: serde_json::Value,
    /// The server's workspace root for a file.
    pub root_for: fn(&Path) -> Option<PathBuf>,
    /// The highlight capture (tree-sitter names, e.g. `function.method`)
    /// for a semantic token's type and modifiers, or `None` to keep the
    /// grammar's colour. Servers add their own types to LSP's standard
    /// ones; map those first and fall back to
    /// [`standard_semantic_capture`].
    pub semantic_capture: fn(ty: &str, modifiers: &[&str]) -> Option<&'static str>,
    /// Ask the user before starting it (a plugin's server, ADR 0018 §6):
    /// who wants it run, and what the answer is remembered by. Built-in
    /// languages' servers need none.
    pub consent: Option<Consent>,
}

/// Who asks to run a language server, and what the answer is kept by
/// (ADR 0018): a plugin's name, and its id and version. The answer is
/// asked again when the key or the command changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Consent {
    /// Shown in the question: "The Zig plugin".
    pub who: String,
    pub key: String,
}

impl LanguageServer {
    /// The `languageId` of a document at `path`.
    pub fn language_for(&self, path: &Path) -> &'static str {
        let ext = path.extension().and_then(|e| e.to_str());
        self.document_languages
            .iter()
            .find(|(e, _)| Some(*e) == ext)
            .map_or(self.language_id, |(_, id)| id)
    }
}

/// A server's program and arguments for its root, if the root chooses
/// them ([`LanguageServer::launch_for`]).
pub type LaunchFor = fn(&Path) -> Option<(String, Vec<String>)>;

/// A server's root for a file without a build system of its own (D-329):
/// the nearest folder above it with `.git`, else its own folder, so a
/// repository gets one server.
pub fn repository_root(file: &Path) -> Option<PathBuf> {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d.join(".git").exists() {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    file.parent().map(Path::to_path_buf)
}

/// How to start `s` (D-329): its command and arguments; a program with an
/// npm package, from where it's installed, else through `npx`.
pub fn server_command(s: &LanguageServer, root: &Path) -> oxide_lsp::ServerCommand {
    if let Some((program, args)) = s.launch_for.and_then(|f| f(root)) {
        return oxide_lsp::ServerCommand {
            program,
            args,
            env: Vec::new(),
        };
    }
    if let Some(program) = s.program_for.and_then(|f| f(&s.command, root)) {
        return oxide_lsp::ServerCommand {
            program,
            args: s.args.iter().map(|a| a.to_string()).collect(),
            env: Vec::new(),
        };
    }
    let args: Vec<String> = s.args.iter().map(|a| a.to_string()).collect();
    if let Some(pkg) = s.npx_package {
        let dirs = crate::agents::program_dirs();
        let mut npx_args: Vec<&str> = vec![s.command.as_str()];
        npx_args.extend(s.args.iter().copied());
        if let Ok(c) = crate::agents::installed_or_npx(
            &dirs,
            &s.command,
            &s.args,
            &format!("--package={pkg}"),
            &npx_args,
        ) {
            return oxide_lsp::ServerCommand {
                program: c.program,
                args: c.args,
                env: c.env,
            };
        }
    }
    // Found where agents are, or in the server's own folders (an app
    // started from the Finder has a short PATH; D-330).
    let mut dirs = crate::agents::program_dirs();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.extend(s.home_dirs.iter().map(|d| Path::new(&home).join(d)));
    }
    let program = crate::agents::find_program_in(&dirs, &s.command)
        .map_or_else(|| s.command.clone(), |p| p.to_string_lossy().into_owned());
    oxide_lsp::ServerCommand {
        program,
        args,
        env: Vec::new(),
    }
}

/// Captures for LSP's standard semantic token types and modifiers (LSP
/// 3.17). Operators and unknown types keep the grammar's colour.
pub fn standard_semantic_capture(ty: &str, modifiers: &[&str]) -> Option<&'static str> {
    let has = |m| modifiers.contains(&m);
    Some(match ty {
        // Static members in italics, read-only variables as constants.
        "variable" | "property" if has("static") => "constant.static",
        "variable" if has("readonly") => "constant",
        "namespace" => "module",
        "type" | "class" | "enum" | "struct" => "type",
        "interface" => "type.interface",
        "typeParameter" => "type.parameter",
        "parameter" => "variable.parameter",
        "variable" => "variable",
        "property" | "event" => "property",
        "enumMember" => "constant",
        "function" => "function",
        "method" => "function.method",
        "macro" => "function.macro",
        "keyword" | "modifier" => "keyword",
        // The grammar colours comments, and injections their contents
        // (Markdown in doc comments); a token over the whole comment would
        // hide those.
        "comment" => return None,
        "string" => "string",
        "regexp" => "string.regexp",
        "number" => "number",
        "decorator" => "attribute",
        _ => return None,
    })
}

/// Every installed language's contributions, merged.
pub fn contributions(languages: &[Box<dyn Language>]) -> LanguageContributions {
    let mut all = LanguageContributions::default();
    for l in languages {
        let c = l.contributions();
        all.grammars.extend(c.grammars);
        all.highlighters.extend(c.highlighters);
        all.file_icons.extend(c.file_icons);
        all.language_servers.extend(c.language_servers);
        all.runnables.extend(c.runnables);
        all.symbol_icons.extend(c.symbol_icons);
        all.settings.extend(c.settings);
        all.server_config.extend(c.server_config);
        all.debug_adapters.extend(c.debug_adapters);
        all.project_templates.extend(c.project_templates);
        all.diagrams.extend(c.diagrams);
        all.tables.extend(c.tables);
        all.config_types.extend(c.config_types);
        all.comments.extend(c.comments);
        all.previews.extend(c.previews);
    }
    all
}

/// The highlighter for `path` from contributions, or plain text.
pub fn highlighter_for(highlighters: &[HighlighterContribution], path: &Path) -> Highlighter {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    highlighters
        .iter()
        .find(|(exts, _)| exts.contains(&ext))
        .map_or_else(
            || Box::new(|_: &str| Vec::new()) as Highlighter,
            |(_, make)| make(),
        )
}

/// Profiles' server settings (by `language_id`) merged over the
/// languages' own.
pub fn tune_servers(
    servers: &mut [LanguageServer],
    settings: &[(&'static str, serde_json::Value)],
) {
    for s in servers {
        for (_, over) in settings.iter().filter(|(id, _)| *id == s.language_id) {
            merge(&mut s.settings, over);
        }
    }
}

/// Deep-merge `over` into `base`: objects key by key, anything else
/// replaced.
pub fn merge(base: &mut serde_json::Value, over: &serde_json::Value) {
    match (base, over) {
        (serde_json::Value::Object(b), serde_json::Value::Object(o)) => {
            for (k, v) in o {
                merge(b.entry(k.clone()).or_insert(serde_json::Value::Null), v);
            }
        }
        (b, o) => *b = o.clone(),
    }
}

/// Run markers (D-142, ADR 0010): each language's runnables, kept where
/// a profile's configuration type for that language makes a configuration
/// of it. A language with none (no profile for its tooling) shows no ▶.
pub fn run_markers(
    runnables: Vec<RunnablesContribution>,
    types: Rc<Vec<ConfigType>>,
) -> Vec<(Vec<&'static str>, RunMarkers)> {
    runnables
        .into_iter()
        .filter_map(|r| {
            let language = r.language;
            if !types
                .iter()
                .any(|t| t.runnables.as_ref().is_some_and(|(l, _)| *l == language))
            {
                return None;
            }
            let types = types.clone();
            let mark = Box::new(move |file: &Path, found: Vec<Runnable>| {
                found
                    .into_iter()
                    .filter_map(|run| {
                        let (t, (name, values)) = types.iter().find_map(|t| {
                            let (l, make) = t.runnables.as_ref()?;
                            (*l == language)
                                .then(|| make(file, &run))
                                .flatten()
                                .map(|m| (t, m))
                        })?;
                        Some(RunMarker {
                            line: run.line,
                            kind: t.id.to_string(),
                            name,
                            values,
                            test: t.test_id.and_then(|f| f(file, &run)),
                        })
                    })
                    .collect()
            });
            Some((r.extensions, RunMarkers { find: r.find, mark }))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::run_configs::{FromRunnable, Values, program_type};
    use serde_json::json;

    #[test]
    fn profile_settings_merge_over_the_languages() {
        let mut s = vec![LanguageServer {
            language_id: "lang",
            extensions: vec!["x"],
            command: "server".into(),
            args: Vec::new(),
            npx_package: None,
            document_languages: Vec::new(),
            home_dirs: Vec::new(),
            program_for: None,
            launch_for: None,
            init_options: None,
            reports_status: false,
            settings: json!({ "a": 1, "check": { "on": false, "keep": true } }),
            root_for: |_| None,
            semantic_capture: standard_semantic_capture,
            consent: None,
        }];
        tune_servers(
            &mut s,
            &[
                ("lang", json!({ "check": { "on": true, "tool": "lint" } })),
                ("other", json!({ "a": 2 })),
            ],
        );
        assert_eq!(
            s[0].settings,
            json!({ "a": 1, "check": { "on": true, "keep": true, "tool": "lint" } })
        );
    }

    #[test]
    fn runnables_become_markers_only_through_a_runner() {
        let find = || -> FindRunnables {
            std::sync::Arc::new(|_, _| {
                vec![
                    Runnable {
                        line: 0,
                        kind: RunnableKind::Main,
                    },
                    Runnable {
                        line: 3,
                        kind: RunnableKind::Test {
                            path: vec!["t".into()],
                        },
                    },
                ]
            })
        };
        let runnables = || {
            vec![RunnablesContribution {
                language: "lang",
                extensions: vec!["x"],
                find: find(),
            }]
        };
        // No profile for the language's tooling: nothing to run.
        assert!(run_markers(runnables(), Rc::new(vec![program_type()])).is_empty());
        // A type that only runs tests.
        let tests_only: FromRunnable = Box::new(|_, r| match &r.kind {
            RunnableKind::Test { path } => Some((
                format!("Test {}", path.join("::")),
                Values::from([("args".to_string(), "test".to_string())]),
            )),
            _ => None,
        });
        let mut t = program_type();
        t.id = "tool";
        t.runnables = Some(("lang", tests_only));
        let m = run_markers(runnables(), Rc::new(vec![t]));
        assert_eq!(m[0].0, ["x"]);
        let found = m[0].1.markers(Path::new("a.x"), "");
        assert_eq!(found.len(), 1);
        assert_eq!(
            (
                found[0].line,
                found[0].kind.as_str(),
                found[0].name.as_str()
            ),
            (3, "tool", "Test t")
        );
    }
}
