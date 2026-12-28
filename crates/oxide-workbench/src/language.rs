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
//! `oxide-lang-<name>` crates, their tooling (profiles) in each one's `src/tooling/` (ADR 0021).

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
    /// Its tooling (ADR 0021): profiles that turn on when they detect their
    /// project (Cargo's, Gradle's…), offered by the language that owns them.
    fn profiles(&self) -> Vec<Box<dyn crate::profile::LanguageProfile>> {
        Vec::new()
    }
    /// The languages it needs (their ids), installed with it as components
    /// (ADR 0021): Kotlin's projects build with Gradle, which is Java's.
    fn requires(&self) -> &'static [&'static str] {
        &[]
    }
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

/// A kind of file New ▸ in the project view makes (D-426), as IntelliJ's
/// "Rust File": the title shown and the extension its name gets (typed
/// without one); its icon is the language's for that extension.
#[derive(Clone, Debug)]
pub struct NewFileType {
    pub title: &'static str,
    pub extension: &'static str,
}

/// A kind of item New ▸ makes from a name and a choice (D-752), as
/// RustRover's New Rust File (attached to its module or not), Rust Module
/// (a file or a folder, public or private) and Cargo Crate (a binary or a
/// library): it writes files (and edits those that declare them), and
/// runs no tool.
#[derive(Clone, Debug)]
pub struct NewItem {
    pub title: &'static str,
    /// A file name whose icon it shows (`new.rs`, `Cargo.toml`).
    pub icon_for: &'static str,
    /// The name field's placeholder.
    pub hint: &'static str,
    /// What to choose under the name; the first to start (none: no
    /// choice).
    pub kinds: Vec<&'static str>,
    /// Make it in `dir` (the folder New ▸ was asked in): the name typed
    /// and the kind chosen (an index into `kinds`); the files to open, or
    /// why it couldn't.
    pub create: NewItemFn,
}

/// Makes a [`NewItem`].
pub type NewItemFn = fn(dir: &Path, name: &str, kind: usize) -> Result<Vec<PathBuf>, String>;

/// What a language adds to the workbench.
/// A command the Terminal completes (S12): its subcommands and options,
/// and what its arguments are; the platform's own and languages' tools
/// (`LanguageContributions::shell_commands`).
#[derive(Clone, Copy, Debug)]
pub struct ShellCommand {
    pub name: &'static str,
    pub description: &'static str,
    pub subcommands: &'static [ShellSubcommand],
    /// Options anywhere after the command.
    pub options: &'static [ShellOption],
    /// What follows it, without a subcommand.
    pub args: ShellArgs,
}

/// A subcommand (`cargo build`): its names (an alias after the first),
/// what it does, its own options and arguments.
#[derive(Clone, Copy, Debug)]
pub struct ShellSubcommand {
    pub names: &'static [&'static str],
    pub description: &'static str,
    pub options: &'static [ShellOption],
    pub args: ShellArgs,
}

/// An option: its spellings (`-r`, `--release`) and what it does.
#[derive(Clone, Copy, Debug)]
pub struct ShellOption {
    pub names: &'static [&'static str],
    pub description: &'static str,
}

/// What a command's arguments are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellArgs {
    /// Files and folders.
    Paths,
    /// Folders only (`cd`).
    Folders,
    /// The repository's branches, then files and folders (`git switch`).
    Branches,
    /// Nothing to complete.
    Nothing,
}

#[derive(Default)]
pub struct LanguageContributions {
    /// tree-sitter grammars (preferred over `highlighters`).
    pub grammars: Vec<GrammarContribution>,
    /// A line-based fallback for languages without a grammar.
    pub highlighters: Vec<HighlighterContribution>,
    /// Icons for the language's source files (D-112).
    pub file_icons: Vec<FileIcon>,
    /// Kinds of file New ▸ offers (D-426).
    pub new_files: Vec<NewFileType>,
    /// Items New ▸ makes from a name and a choice (D-752).
    pub new_items: Vec<NewItem>,
    /// Its language server (D-075); profiles may tune its settings.
    pub language_servers: Vec<LanguageServer>,
    /// Where files of these extensions can be run (D-142).
    pub runnables: Vec<RunnablesContribution>,
    /// Gutter icons that show something (D-802: compare a response with
    /// the one before).
    pub gutter_links: Vec<GutterLinksContribution>,
    /// A toolbar over its files' editors (D-803: a request file's Run
    /// All and environment).
    pub editor_toolbars: Vec<EditorToolbarContribution>,
    /// What pasting into its files makes of the clipboard's text (D-804:
    /// a cURL command becomes a request).
    pub pastes: Vec<PasteContribution>,
    /// What a file dropped into its files inserts (S25: an `<img>` tag in
    /// HTML, a link in Markdown).
    pub drops: Vec<DropContribution>,
    /// Code of other languages in its files (S25: Markdown's code
    /// blocks), for Edit Code Fragment.
    pub fragments: Vec<FragmentContribution>,
    /// Postfix completion's templates (S25: `.if`, `.for`, `.log`).
    pub postfix: Vec<crate::postfix::PostfixContribution>,
    /// Status bar choices for its files (D-906: the JSON schema in use).
    pub file_status: Vec<FileStatus>,
    /// Its web frameworks' endpoints (D-914: Axum's routes), for the
    /// Endpoints tool window, request files' completion and navigation.
    pub endpoints: Vec<EndpointsContribution>,
    /// What it does with any language's endpoints (D-914: request files'
    /// Generate Request and usages), in the Endpoints window's menu.
    pub endpoint_actions: Vec<EndpointAction>,
    /// Inlay hints of its own (D-914: Axum's routes' whole paths), shown
    /// with the language server's.
    pub inlays: Vec<InlaysContribution>,
    /// Extensions whose files are named after what they declare (D-912: a
    /// TypeScript file and its class): renaming a symbol named as its file
    /// renames the file too.
    pub rename_files: Vec<&'static str>,
    /// What implements what, for the gutter's markers (D-482).
    pub hierarchy: Vec<HierarchyContribution>,
    /// OxIDE's own ⌥Enter intentions (D-505).
    pub intentions: Vec<IntentionContribution>,
    /// Abbreviations expanded with Tab (S23: Emmet), and Surround with
    /// Emmet's wrapping.
    pub abbreviations: Vec<AbbreviationContribution>,
    /// Its intentions as Settings ▸ Editor ▸ Intentions lists them (S23):
    /// OxIDE's own and its server's, each described.
    pub intention_catalogue: Vec<IntentionInfo>,
    /// Its inspections (D-710): the catalogue, how its server's problems
    /// map to them, suppressing them, and passes OxIDE runs itself.
    pub inspections: Vec<crate::inspections::InspectionContribution>,
    /// Words the spellchecker knows in any file (D-723): its keywords,
    /// types and tools (one a line; `#` lines are comments), which the
    /// platform's list doesn't name.
    pub dictionary: Vec<&'static str>,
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
    /// Its tools' commands, for the Terminal's completion (S12).
    pub shell_commands: Vec<ShellCommand>,
    /// What types in pairs in its files, where not the usual `()[]{}`
    /// and `"` (D-583).
    pub pairs: Vec<PairsContribution>,
    /// Its own keys: Enter, Tab and the like in its files (D-674).
    pub keys: Vec<KeysContribution>,
    /// Tables in its files (D-1092): lined up in the view, with markers
    /// over their columns and before their rows.
    pub text_tables: Vec<TablesContribution>,
    /// Its own editor commands (D-675): actions in its files, with keys,
    /// in the floating toolbar over a selection and the Insert popup.
    pub commands: Vec<CommandsContribution>,
    /// How its statements end, for Complete Current Statement (D-587).
    pub statements: Vec<StatementsContribution>,
    /// Code to show colour schemes on (D-592).
    pub scheme_demos: Vec<SchemeDemo>,
    /// How Optimize Imports is asked of its server, where not the
    /// standard `source.organizeImports` action (D-593).
    pub imports: Vec<ImportsContribution>,
    /// Requests of its server's own, as actions (D-595).
    pub server_requests: Vec<ServerRequest>,
    /// Change Signature's readers (D-603).
    pub signatures: Vec<SignatureContribution>,
    /// Move (D-604).
    pub moves: Vec<MoveContribution>,
    /// Live templates: its context kinds, templates and functions
    /// (D-627).
    pub live_templates: Vec<crate::live_templates::LiveTemplatesContribution>,
    /// A preview of its files beside their editor (D-316).
    pub previews: Vec<PreviewContribution>,
    /// Shaders drawn live beside their editors (D-555).
    pub shader_previews: Vec<ShaderPreviewContribution>,
    /// New Project's templates for the language (D-376).
    pub project_templates: Vec<ProjectTemplate>,
    /// Draws the language's code blocks in documents as pictures (a
    /// diagram language's, D-384).
    pub diagrams: Vec<DiagramContribution>,
    /// Shows its files as an editable table beside their text (CSV, TSV;
    /// D-387).
    pub tables: Vec<TableContribution>,
    /// Shows its files as an outline of keys and values beside their text
    /// (property lists).
    pub outlines: Vec<OutlineContribution>,
    /// Files it owns that an extension doesn't say (D-396): by name
    /// (`.bashrc`), or by the `#!` interpreter of a file without one.
    pub file_types: Vec<FileTypeContribution>,
    /// How to fetch and run a program that isn't installed (a language
    /// server, an agent) from its package registry, with the user's
    /// package manager (D-408); the default is npx.
    pub fetcher: Option<crate::agents::Fetcher>,
    /// Its pages in the documentation (D-431).
    pub docs: Vec<crate::docs::DocPage>,
    /// Tools it can install from Settings ▸ Components (D-570): its
    /// servers' programs, from where their projects publish them.
    pub components: Vec<crate::components::Component>,
}

/// A file's rows as a table (D-387): its header (if its first row is
/// one) and the rows under it, each a cell per column. The language reads
/// and writes its text; the workbench edits the table.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TableText {
    pub header: Option<Vec<String>>,
    pub rows: Vec<Vec<String>>,
    /// Each record's bytes in the text it was read from, the header's
    /// first (S26: a cell's edit is written in place); empty: unknown.
    pub spans: Vec<std::ops::Range<usize>>,
    /// Lines that aren't records (comments), kept to be written back:
    /// the record they come before (header included), and the line.
    pub kept: Vec<(usize, String)>,
}

/// A table language (D-387): the files it reads (by extension), how its
/// text becomes a [`TableText`], and how one is written back in the style
/// of the text it came from (`original`: its separator, quoting, line
/// endings).
#[derive(Clone)]
pub struct TableContribution {
    pub extensions: Vec<&'static str>,
    /// `options`: the file's format as Configure Format left it (S26;
    /// empty: as the text shows).
    pub read: fn(text: &str, extension: &str, options: &str) -> TableText,
    pub write: fn(table: &TableText, original: &str, extension: &str, options: &str) -> String,
    /// One record as written (S26): a cell's edit written in place in a
    /// large file, rather than the whole text.
    pub write_row: Option<WriteRow>,
    /// Configure Format (S26).
    pub format: Option<TableFormat>,
}

/// One record as its file writes it (S26): the record, the original
/// text (its format), the extension and the file's options.
pub type WriteRow = fn(record: &[String], original: &str, extension: &str, options: &str) -> String;

/// A table language's format settings (S26, IntelliJ's Configure CSV
/// Format): a form for the file's options, the options from its answer,
/// and named presets.
#[derive(Clone, Copy)]
pub struct TableFormat {
    pub title: &'static str,
    pub fields: fn(options: &str, text: &str, extension: &str) -> Vec<FormField>,
    pub options: fn(values: &[String]) -> String,
    pub presets: fn() -> Vec<(&'static str, String)>,
}

/// Files of nested keys and values (property lists), shown as an outline
/// beside their text: rows that open, edited in place. Rows are numbered
/// from the document's first, each before those in it. A row changed is
/// asked of the text, and only what it changes is written.
#[derive(Clone)]
pub struct OutlineContribution {
    /// The files, by extension; also those in a binary format
    /// ([`oxide_text::BinaryFormat`]) for one of them, whatever their own.
    pub extensions: Vec<&'static str>,
    /// What the outline is called ("Property List").
    pub title: &'static str,
    pub columns: Vec<&'static str>,
    /// The rows, or why the text has none.
    pub read: fn(text: &str) -> Result<Vec<OutlineRow>, String>,
    /// All of a cell's text, to edit.
    pub text: fn(text: &str, row: usize, column: usize) -> Result<String, String>,
    /// The edits that make a change, or why it can't be made.
    pub act:
        fn(text: &str, act: &oxide_ui::kit::widgets::OutlineAct) -> Result<OutlineChange, String>,
    /// A row as text, for the clipboard.
    pub copy: fn(text: &str, row: usize) -> Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutlineRow {
    pub depth: usize,
    /// Whether it can hold rows.
    pub expandable: bool,
    /// Its path: which row it is once the text around it changed.
    pub key: String,
    pub cells: Vec<OutlineCell>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutlineCell {
    /// What's shown (the start of something long).
    pub text: String,
    pub editor: OutlineCellEditor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutlineCellEditor {
    Fixed,
    Text,
    Choice(&'static [&'static str]),
}

/// An outline's change as its text's: what replaces what (bytes, apart
/// from each other), and the row to select after.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OutlineChange {
    pub edits: Vec<(std::ops::Range<usize>, String)>,
    pub select: usize,
}

/// A diagram language (D-384): the names its code blocks are fenced with
/// (`mermaid`), and how to draw one as SVG in the theme's colours.
#[derive(Clone)]
pub struct DiagramContribution {
    pub names: Vec<&'static str>,
    pub render: fn(source: &str, colors: &DiagramColors) -> Result<String, String>,
    /// Its text for a graph a profile draws (S21: Show Diagram), if it
    /// can write one; fenced with the first name.
    pub graph: Option<fn(&crate::diagrams::Graph, &crate::diagrams::Layout) -> String>,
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

impl DiagramColors {
    /// For a printed or exported page (S25: Export to HTML or PDF): the
    /// Light theme's diagram colours on white, whatever the UI's theme.
    pub fn page() -> Self {
        let s = |v: &str| v.to_string();
        Self {
            dark: false,
            background: s("#ffffff"),
            node: s("#f3f3f3"),
            node_border: s("#8a8a8a"),
            text: s("#1f1f1f"),
            line: s("#6e6e6e"),
            group: s("#f7f7f7"),
            note: s("#fff5d6"),
            note_border: s("#d9b45a"),
            accent: s("#e3ebfc"),
            font: s("Inter"),
        }
    }
}

/// The languages' diagrams, for exports (S25): set by the window.
static ALL_DIAGRAMS: std::sync::Mutex<Vec<DiagramContribution>> = std::sync::Mutex::new(Vec::new());

pub fn set_all_diagrams(diagrams: Vec<DiagramContribution>) {
    if let Ok(mut d) = ALL_DIAGRAMS.lock() {
        *d = diagrams;
    }
}

/// A code block of a diagram's language drawn for a page, if a language
/// draws `lang`.
pub fn render_diagram(lang: &str, code: &str) -> Option<Result<String, String>> {
    let render = ALL_DIAGRAMS.lock().ok().and_then(|d| {
        d.iter()
            .find(|d| d.names.iter().any(|n| n.eq_ignore_ascii_case(lang)))
            .map(|d| d.render)
    })?;
    Some(render(code, &DiagramColors::page()))
}

/// Code blocks coloured by these grammars' languages, as previews colour
/// them (for a host without a workbench: the UI kitchen sink, D-384).
pub fn code_styler(grammars: Vec<GrammarContribution>) -> oxide_ui::kit::widgets::CodeStyler {
    crate::syntax::Syntax::new(grammars).code_styler()
}

/// Drawn diagrams change when a worker finishes one (S25: PlantUML's,
/// drawn by Java): previews render again.
static DIAGRAMS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static DIAGRAM_WAKERS: std::sync::Mutex<Vec<oxide_ui::Waker>> = std::sync::Mutex::new(Vec::new());

/// A diagram finished drawing elsewhere (any thread): previews show it.
pub fn diagrams_changed() {
    DIAGRAMS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if let Ok(w) = DIAGRAM_WAKERS.lock() {
        for w in w.iter() {
            w.wake();
        }
    }
}

/// How many times diagrams have changed (previews compare).
pub fn diagrams_generation() -> u64 {
    DIAGRAMS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Wake `waker`'s window when diagrams change.
pub fn wake_on_diagrams(waker: oxide_ui::Waker) {
    if let Ok(mut w) = DIAGRAM_WAKERS.lock() {
        w.push(waker);
    }
}

/// Tools languages asked to download (S25: PlantUML): who wants each, and
/// it. The window asks first (consent), then fetches it.
static TOOL_ASKS: std::sync::Mutex<Vec<(String, ServerDownload)>> =
    std::sync::Mutex::new(Vec::new());

/// Ask for `d` to be downloaded for `who` ("PlantUML diagrams"), once:
/// the user is asked first. Any thread.
pub fn request_tool(who: &str, d: &ServerDownload) {
    if let Ok(mut asks) = TOOL_ASKS.lock()
        && !asks.iter().any(|(_, x)| x.folder == d.folder)
    {
        asks.push((who.to_string(), d.clone()));
    }
    if let Ok(w) = DIAGRAM_WAKERS.lock() {
        for w in w.iter() {
            w.wake();
        }
    }
}

/// Tools turned down this session (Not Now: asked again next time).
static TOOLS_DECLINED: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());

/// Whether the user turned `d` down this session.
pub fn tool_declined(d: &ServerDownload) -> bool {
    TOOLS_DECLINED.lock().is_ok_and(|v| v.contains(&d.folder))
}

pub(crate) fn decline_tool(d: &ServerDownload) {
    if let Ok(mut v) = TOOLS_DECLINED.lock()
        && !v.contains(&d.folder)
    {
        v.push(d.folder);
    }
}

/// The next tool asked for, taken.
pub(crate) fn next_tool_ask() -> Option<(String, ServerDownload)> {
    let mut asks = TOOL_ASKS.lock().ok()?;
    (!asks.is_empty()).then(|| asks.remove(0))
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
    /// Lines New Project shows under it (D-755: RustRover's toolchain and
    /// standard library), once found; `wake` is called when they are.
    pub details: Option<TemplateDetails>,
    /// Buttons under the lines while they apply (S19: RustRover's Install
    /// Rustup and Download via Rustup in New Project).
    pub actions: Vec<TemplateAction>,
    /// Fields New Project asks for besides the name and location (S22:
    /// a template's Git URL), their last values remembered.
    pub fields: Vec<TemplateField>,
    /// Makes the project by running a tool instead of writing `files`
    /// (S22: cargo-generate), on a thread of its own while New Project
    /// says so; it makes `request.dir`.
    pub generate: Option<Generate>,
}

/// Makes a project for a template (S22).
pub type Generate = fn(&GenerateRequest) -> Result<(), String>;

/// A field of a template's (S22).
#[derive(Clone, Copy)]
pub struct TemplateField {
    pub label: &'static str,
    /// Shown while it's empty.
    pub placeholder: &'static str,
    /// Create stays off while it's empty.
    pub required: bool,
}

/// What a template's `generate` makes (S22).
#[derive(Clone, Debug, PartialEq)]
pub struct GenerateRequest {
    /// The folder the project goes in, and its own folder in that.
    pub location: std::path::PathBuf,
    pub dir: std::path::PathBuf,
    pub name: String,
    /// The template's fields' values, in their order, trimmed.
    pub values: Vec<String>,
}

/// A New Project button (S19): its title, whether it shows now (never
/// waits), and what it does (on a thread of its own; `wake` when the
/// lines change).
#[derive(Clone, Copy)]
pub struct TemplateAction {
    pub title: &'static str,
    pub shown: fn() -> bool,
    pub run: fn(wake: std::sync::Arc<dyn Fn() + Send + Sync>),
}

/// Works out a template's lines (see [`ProjectTemplate::details`]): never
/// waits; `None` until found.
pub type TemplateDetails =
    fn(wake: std::sync::Arc<dyn Fn() + Send + Sync>) -> Option<Vec<(String, String)>>;

/// A preview of a language's files (D-316): their editor tab can show it
/// beside the text, or alone (a view menu at its top right, as
/// IntelliJ's). `to_markup` gives the text to show as the doc renderer's
/// markup (CommonMark, as language servers' hovers): a markup language's
/// own text as it is, another's converted.
/// A shading language's live preview (D-555):
/// its files drawn on a plane or a sphere beside their editors, their
/// uniforms editable under the picture. `prepare` turns a file's text (it
/// may read the file's pair beside it) into the renderer's program, or
/// its errors where they are.
#[derive(Clone)]
pub struct ShaderPreviewContribution {
    pub extensions: Vec<&'static str>,
    /// The file's path and text, and the switches turned on (of the
    /// program's `defines`).
    pub prepare: ShaderPrepare,
    /// The language's part of the header's info line (D-1112), as
    /// `PreviewContribution::info`.
    pub info: Option<fn(&std::path::Path, &str) -> String>,
}

/// A shader file's path and text, and the switches turned on, as the
/// preview's program or its errors (`ShaderPreviewContribution::prepare`).
pub type ShaderPrepare = fn(
    &std::path::Path,
    &str,
    &[String],
) -> Result<
    oxide_render::shader_preview::Program,
    Vec<oxide_render::shader_preview::CompileError>,
>;

#[derive(Clone)]
pub struct PreviewContribution {
    pub extensions: Vec<&'static str>,
    pub to_markup: fn(&str) -> String,
    /// The setting that keeps the preview scrolled level with the editor
    /// (D-673); `None`: it isn't.
    pub sync_scroll: Option<&'static str>,
    /// The line of the heading a link's `#anchor` names in a document's
    /// text, for links between documents in the preview (D-672).
    pub anchor_line: Option<fn(&str, &str) -> Option<usize>>,
    /// The language's part of the header's info line (D-1112), before the
    /// lines and size every previewed file shows: what the text is
    /// ("Markdown · 1,204 words"). Cheap: run when the text changes.
    pub info: Option<fn(&std::path::Path, &str) -> String>,
}

/// `n` and the noun for it, its digits grouped: "1 line", "1,204 words"
/// (D-1112).
pub fn counted(n: usize, one: &str, many: &str) -> String {
    let digits = n.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(c);
    }
    format!("{grouped} {}", if n == 1 { one } else { many })
}

/// How OxIDE talks to a debug adapter (D-416).
pub use oxide_dap::Transport as DebugTransport;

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
    /// Its arguments (D-416: `dap --listen=127.0.0.1:0` for Delve).
    pub args: Vec<&'static str>,
    /// How OxIDE talks to it: standard input and output, or TCP where it
    /// says it listens (D-416).
    pub transport: DebugTransport,
    /// Its exception breakpoints (DAP's `exceptionBreakpointFilters`, D-476):
    /// offered in View Breakpoints, sent with `setExceptionBreakpoints`.
    pub exception_filters: Vec<ExceptionFilter>,
    /// The language's part of `launch` (merged under the profile's).
    pub launch: fn(&crate::settings::Settings) -> serde_json::Value,
    /// Its console (S14): a tab of the Debug window where you type what
    /// the debugger evaluates (DAP's `evaluate` in the `repl` context), as
    /// IntelliJ's LLDB tab; `None`: it has none (as IntelliJ's Java).
    pub console: Option<DebugConsole>,
    /// How it attaches to a running process (S14: Attach to Process),
    /// if it can.
    pub attach: Option<DebugAttach>,
    /// Force Step Into (S19): what its console runs before and after a
    /// step into so the step goes into code its stepping filters (or
    /// the lack of debug information) would skip; `None`: a plain step
    /// into, as it has none.
    pub force_step_into: Option<fn(&crate::settings::Settings) -> ForceStepInto>,
    /// Set Execution Point (S22) where the adapter can't jump by DAP's
    /// `goto`: its console's command moving the stopped thread to a line
    /// (0-based) of a file, as CLion's LLDB `thread jump`.
    pub jump: Option<JumpCommand>,
    /// Frozen threads (S22) where the adapter can't resume one alone by
    /// DAP's `singleThread`.
    pub continue_threads: Option<ContinueThreads>,
    /// The adapter as the settings choose it (S22: Rust's LLDB or GDB):
    /// its program, arguments, console, launch and commands adjusted once
    /// they're made from the fields above, when a session starts.
    pub tune: Option<fn(&crate::settings::Settings, &mut crate::debug::AdapterSpec)>,
}

/// A console command moving the execution point (S22).
pub type JumpCommand = fn(&std::path::Path, usize) -> String;

/// Resuming some threads alone through an adapter's console (S22: frozen
/// threads): the command listing the threads, and the command resuming
/// those of these ids, from that listing (`None`: it can't).
#[derive(Clone, Copy, Debug)]
pub struct ContinueThreads {
    pub list: &'static str,
    pub command: fn(&str, &[i64]) -> Option<String>,
}

/// Console commands around a forced step into (S19), sent as DAP
/// `evaluate` requests in the `repl` context.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ForceStepInto {
    pub before: Vec<String>,
    pub after: Vec<String>,
}

/// A running process, as Attach to Process lists it (S14).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProcessInfo {
    pub pid: u32,
    pub name: String,
    /// Its executable.
    pub path: String,
    /// Its command line (the executable's path where it can't be read).
    pub command: String,
}

/// How a debug adapter attaches to a running process (S14), as
/// IntelliJ's attach debugger types: the group its processes are listed
/// under, which processes it can debug, and `attach`'s arguments for one
/// (merged over the adapter's `launch`).
#[derive(Clone, Copy)]
pub struct DebugAttach {
    pub label: &'static str,
    pub accepts: fn(&ProcessInfo) -> bool,
    pub args: fn(&ProcessInfo) -> serde_json::Value,
    /// Attach to an Unstarted Process (S22): `attach`'s arguments to wait
    /// for a process of this name or path to start; `None`: it can't.
    pub wait_for: Option<fn(&str) -> serde_json::Value>,
}

/// A debug adapter's console (S14): its tab's title and its prompt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DebugConsole {
    pub title: &'static str,
    pub prompt: &'static str,
}

/// An adapter's exception breakpoint (D-476): stop when an exception it
/// names is thrown.
#[derive(Clone, Debug, PartialEq)]
pub struct ExceptionFilter {
    /// The filter's id in `setExceptionBreakpoints`.
    pub id: &'static str,
    /// Its row in View Breakpoints ("Java: uncaught exceptions").
    pub label: &'static str,
    /// On until the user says otherwise.
    pub default: bool,
    /// A function to stop in instead (D-613): for what the adapter has no
    /// exception filter for, such as Rust's panics under lldb-dap
    /// (`rust_panic`), sent with `setFunctionBreakpoints`.
    pub function: Option<&'static str>,
    /// A boolean setting that turns it on and off instead of its row in
    /// View Breakpoints (D-635: RustRover's Settings ▸ Debugger ▸ Rust ▸
    /// Break on panic); `default` is then the setting's.
    pub setting: Option<&'static str>,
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
    /// A command line written in the file (D-678: a shell command in a
    /// Markdown code block), run as it is.
    Command { command: String },
    /// One of the things a file holds that run each on its own, by name
    /// (D-801: a request in a request file); `name` empty: all of them.
    Entry { name: String },
}

/// Finds a file's runnables from its path and text.
/// Plain text in, so it may run on a worker thread (D-205).
pub type FindRunnables = std::sync::Arc<dyn Fn(&Path, &str) -> Vec<Runnable> + Send + Sync>;

/// A place in a file's type hierarchy (D-482, D-491): the gutter marks it
/// with IntelliJ's implements / implemented icons, and the language server
/// says where the other end is. Found by [`hierarchy_query`] from a
/// language's `hierarchy.scm`.
#[derive(Clone, Debug, PartialEq)]
pub struct HierarchyItem {
    /// Where its name is: 0-based line, char column and UTF-16 column (as
    /// a language server counts).
    pub line: usize,
    pub column: usize,
    pub column16: u32,
    /// Its last line (Go to Super Method from inside it).
    pub end_line: usize,
    pub name: String,
    /// What it's in or implements, by name: an interface member's
    /// interface, an implementing member's first supertype (empty for an
    /// interface or type).
    pub parent: String,
    pub kind: HierarchyKind,
    /// The supertypes as written: an interface's or type's own, an
    /// implementing member's container's.
    pub supers: Vec<SuperName>,
    /// A member's interface or type: its index in the same list.
    pub owner: Option<usize>,
}

/// A supertype as written (`fmt::Display`, `Base<T>`): its bare name
/// (`Display`, `Base`) and where that name is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SuperName {
    pub name: String,
    pub line: usize,
    pub column16: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HierarchyKind {
    /// An interface (a trait, a protocol): marked when it has
    /// implementations.
    Interface,
    /// A type (a struct, an enum, a class): marked when it has
    /// implementations (what the language server's Go to Implementation
    /// finds for it).
    Type,
    /// A member that may be implemented or overridden: an interface's
    /// (`provided` if it has a default, so it's overridden rather than
    /// implemented), or a type's that subtypes may override. `what` it is,
    /// in words ("method", "type", "constant").
    Member { provided: bool, what: &'static str },
    /// A member of an implementation or subtype: it implements, or
    /// overrides, a supertype's. `certain` when the syntax says so (a
    /// trait impl's item, an `override` keyword); otherwise a candidate,
    /// marked only once its supertype's member is found.
    Implementing { what: &'static str, certain: bool },
}

/// Finds a file's hierarchy items from its text. Plain text in, so it may
/// run on a worker thread.
pub type FindHierarchy = std::sync::Arc<dyn Fn(&str) -> Vec<HierarchyItem> + Send + Sync>;

/// Whether the interface member named on a line (0-based) of a file's
/// text has a default, so implementing it overrides. Text alone: it reads
/// sources of any age (a standard library's).
pub type HasDefault = std::sync::Arc<dyn Fn(&str, usize) -> bool + Send + Sync>;

/// How the "up" end of an implementing member is found (D-491).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpStrategy {
    /// The server's `textDocument/declaration` goes there.
    Declaration,
    /// Its supertypes' definitions (`textDocument/definition` on their
    /// names as written), then a member of the same name in them, up to
    /// three levels. Needs only definitions, which every server has.
    SupersByName,
    /// The server's `textDocument/implementation` answers both ways: on a
    /// concrete member, with the interface members it satisfies.
    Implementation,
}

/// How the "down" end (implementations, overrides) is found (D-491).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownStrategy {
    /// The server's `textDocument/implementation`.
    Implementation,
    /// `textDocument/references`, kept where a reference is a supertype as
    /// written (for a type) or an implementing member (for a member):
    /// for servers without `implementation`.
    References,
}

/// One of OxIDE's own intentions at the caret (D-505): its edits are
/// byte ranges of the text it was found in, in order, not overlapping.
#[derive(Clone, Debug, PartialEq)]
pub struct Intention {
    /// What it is, the same in every language (`invert-if`), for telling
    /// it apart from a server's action that does the same.
    pub id: &'static str,
    pub title: String,
    pub edits: Vec<(std::ops::Range<usize>, String)>,
    /// Where the caret goes, as a byte offset in the text after the edits
    /// (a Surround With template's condition); `None`: where it was.
    pub caret: Option<usize>,
}

/// A language's abbreviations (S23: Emmet) for files of `extensions`:
/// `expand`, given the line's text before the caret and one indent level,
/// where the abbreviation starts in it (bytes) and its expansion, an LSP
/// snippet whose later lines are indented relative to the first (tried
/// on Tab after live templates); `wrap`, given an abbreviation, the text
/// to wrap and the indent level, the text wrapped (Surround with Emmet).
/// See [`AbbreviationContribution::expand`].
pub type ExpandAbbreviation = fn(&str, &str) -> Option<(usize, String)>;
/// See [`AbbreviationContribution::wrap`].
pub type WrapAbbreviation = fn(&str, &str, &str) -> Option<String>;

#[derive(Clone)]
pub struct AbbreviationContribution {
    pub extensions: Vec<&'static str>,
    pub expand: ExpandAbbreviation,
    pub wrap: Option<WrapAbbreviation>,
}

/// An intention as Settings ▸ Editor ▸ Intentions lists it (S23): its id
/// (a native intention's [`Intention::id`], or the id a server gives its
/// action, [`server_intention_id`]), its title, what it does, an example
/// (before and after; either may be empty), and its language (filled in
/// as the languages' contributions are gathered).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct IntentionInfo {
    pub id: String,
    pub title: String,
    pub description: String,
    pub before: String,
    pub after: String,
    pub language: String,
}

/// The id a server gives one of its actions, when it gives one: the
/// `data.id` it sends with an action to resolve, up to its first colon
/// (`add_explicit_type:RefactorRewrite:0`).
pub fn server_intention_id(raw: &serde_json::Value) -> Option<String> {
    let id = raw.get("data")?.get("id")?.as_str()?;
    let id = id.split(':').next().unwrap_or(id);
    (!id.is_empty()).then(|| id.to_string())
}

/// What turns an action off in `intentions.disabled` (S23): its own id,
/// or for a server's action without one, `title:` and its title.
pub fn disabled_key_of_server(a: &oxide_lsp::CodeAction) -> String {
    server_intention_id(&a.raw).unwrap_or_else(|| format!("title:{}", a.title))
}

/// A Surround With template (D-507): what goes before and after the lines
/// surrounded, which are indented one level inside. `$0` marks where the
/// caret goes; an empty `tail` adds no closing line (Python).
#[derive(Clone, Copy, Debug)]
pub struct SurroundTemplate {
    pub title: &'static str,
    pub head: &'static str,
    pub tail: &'static str,
}

/// Finds the intentions for a selection (byte range; empty: the caret) in
/// a file's text. Plain text in, so it may run on a worker thread.
pub type FindIntentions =
    std::sync::Arc<dyn Fn(&str, std::ops::Range<usize>) -> Vec<Intention> + Send + Sync>;

/// Finds intentions that need the file's path too (Python's add import
/// searches the project, D-510): (path, text, selection).
pub type FindIntentionsAt = std::sync::Arc<
    dyn Fn(&std::path::Path, &str, std::ops::Range<usize>) -> Vec<Intention> + Send + Sync,
>;

/// A language's own intentions, for files of `extensions` (D-505).
#[derive(Clone)]
pub struct IntentionContribution {
    pub extensions: Vec<&'static str>,
    pub find: FindIntentions,
    /// Code action kinds of the language's server to keep out of ⌥Enter
    /// (prefixes: a browser or command that isn't an edit, D-504).
    pub hide_kinds: Vec<&'static str>,
    /// Surround With's templates (⌥⌘T, D-507).
    pub surround: Vec<SurroundTemplate>,
    /// Unwrap/Remove's choices at the caret (D-507), from the query's
    /// `@unwrap` shapes (`intentions_query::unwrapper`).
    pub unwrap: Option<FindIntentions>,
    /// ⌥Enter's intentions that need the file's path (D-510), after
    /// `find`'s.
    pub find_at: Option<FindIntentionsAt>,
    /// Titles of the server's actions to keep out of ⌥Enter, by suffix (a
    /// dialog's other button offered as an action, D-504).
    pub hide_titles: Vec<&'static str>,
}

/// How a language writes what the intentions engine writes (D-505).
#[derive(Clone, Copy, Debug)]
pub struct IntentionSyntax {
    /// Logical not, as written before an operand (`!`, `not `).
    pub not: &'static str,
    /// The operators that are logical and and or, and how to write them.
    pub and: &'static [&'static str],
    pub or: &'static [&'static str],
    pub write_and: &'static str,
    pub write_or: &'static str,
    /// Comparisons and their negations (`<` and `>=`), both ways round.
    pub negated: &'static [(&'static str, &'static str)],
    /// Comparisons and what they become with their operands swapped (`<`
    /// and `>`; `==` and `==`).
    pub flipped: &'static [(&'static str, &'static str)],
    pub true_: &'static str,
    pub false_: &'static str,
    /// Templates (D-513): `$c` the condition, `$t` and `$e` the then and
    /// else statements, `$i` the if's indent, `$u` one indent unit, `$a`
    /// and `$b` a ternary's branches, `$x` a value, `$v` a target.
    ///
    /// An if/else statement (`if ($c) {\n$i$u$t\n$i} else {…}`).
    pub if_else: &'static str,
    /// A return of `$x`, and an assignment of `$x` to `$v`.
    pub return_stmt: &'static str,
    pub assign_stmt: &'static str,
    /// A conditional expression, if the language has one: "Replace 'if
    /// else' with '?:'" (D-509).
    pub ternary: Option<&'static str>,
}

/// A language's hierarchy items, for files of `extensions` (D-482, D-491).
#[derive(Clone)]
pub struct HierarchyContribution {
    pub extensions: Vec<&'static str>,
    pub find: FindHierarchy,
    /// Whether a member has a default, from text (else the found items'
    /// `Member { provided }` say).
    pub has_default: Option<HasDefault>,
    pub up: UpStrategy,
    pub down: DownStrategy,
}

impl HierarchyContribution {
    /// From a `hierarchy.scm` query on `language` (see
    /// [`hierarchy_query`]), with the default strategies: up by
    /// supertypes' names, down by `implementation`.
    pub fn from_query(
        extensions: Vec<&'static str>,
        language: oxide_syntax::tree_sitter::Language,
        query: &str,
    ) -> Result<Self, String> {
        Ok(Self {
            extensions,
            find: crate::hierarchy_query::finder(language, query)?,
            has_default: None,
            up: UpStrategy::SupersByName,
            down: DownStrategy::Implementation,
        })
    }

    pub fn up(mut self, up: UpStrategy) -> Self {
        self.up = up;
        self
    }

    pub fn down(mut self, down: DownStrategy) -> Self {
        self.down = down;
        self
    }

    pub fn has_default(mut self, f: HasDefault) -> Self {
        self.has_default = Some(f);
        self
    }
}

/// Icons in the gutter that show something (D-802), for files of
/// `extensions`: found from a file's path, its text and the project's
/// root, again when the text changes. Plain text in: no disk read per
/// edit (a click finds out whether the target is there).
#[derive(Clone)]
pub struct GutterLinksContribution {
    pub extensions: Vec<&'static str>,
    pub find: fn(&Path, &str, &Path) -> Vec<GutterLink>,
}

/// A gutter icon that shows something when clicked (D-802).
#[derive(Clone, Debug, PartialEq)]
pub struct GutterLink {
    /// 0-based.
    pub line: usize,
    pub icon: GutterLinkIcon,
    /// Its tooltip.
    pub tip: String,
    pub target: GutterTarget,
}

/// The platform's icons a gutter link may show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GutterLinkIcon {
    /// Compare (IntelliJ's diff icon).
    Compare,
    /// A web endpoint (D-914).
    Endpoint,
    /// Documentation on the web (S19: docs.rs for a dependency).
    Docs,
    /// A picture (S25: an image a document shows).
    Image,
}

/// What a gutter link shows.
#[derive(Clone, Debug, PartialEq)]
pub enum GutterTarget {
    /// A file, opened.
    Open(PathBuf),
    /// Two files compared: `older` on the left, `newer` on the right.
    Compare { older: PathBuf, newer: PathBuf },
    /// An endpoint (D-914), shown in the Endpoints tool window: its method
    /// and path.
    Endpoint { method: String, path: String },
    /// A web page, opened in the browser (S19).
    Url(String),
    /// The caret put at a byte, then an editor command run there (S25:
    /// an image's Configure Image dialog).
    Command { action: &'static str, at: usize },
}

/// A web endpoint (D-914): a route a framework serves, found in the
/// project's code.
#[derive(Clone, Debug, PartialEq)]
pub struct Endpoint {
    /// The framework's name ("axum"), the window's group.
    pub framework: String,
    /// `GET`, `POST`…; `*` for any.
    pub method: String,
    /// The whole path, prefixes joined (`/todos/{id}`).
    pub path: String,
    /// The handler's name, if it's one (not a closure).
    pub handler: Option<String>,
    /// Where it's handled: the handler's declaration (0-based line), else
    /// the route's.
    pub file: PathBuf,
    pub line: u32,
    /// Its query's parameters, where the handler says (Axum's `Query<T>`:
    /// `T`'s fields).
    pub query: Vec<String>,
    /// The address the app serves at, where the code says
    /// (`http://localhost:3000`).
    pub base_url: Option<String>,
    /// Where the route names its path: the file and the byte just after
    /// the path's string (its inlay hint's place), if it's written there.
    pub route: Option<(PathBuf, usize)>,
}

/// A language's web frameworks (D-914): its endpoints in a project's
/// folder, found by reading its files (run off the UI thread), and the
/// extensions whose changes ask for them again.
#[derive(Clone)]
pub struct EndpointsContribution {
    pub extensions: Vec<&'static str>,
    pub find: fn(&Path) -> Vec<Endpoint>,
}

/// A language's own inlay hints (D-914), for files of `extensions`: for a
/// file (its path, text and the project's folder), each hint's byte and
/// label, shown after the text before it.
#[derive(Clone)]
pub struct InlaysContribution {
    pub extensions: Vec<&'static str>,
    pub find: fn(&Path, &str, &Path) -> Vec<(usize, String)>,
}

/// Something a language does with an endpoint (D-914), from the
/// Endpoints window's menu and the gutter's: its title, and what it gives
/// for an endpoint in a project's folder.
#[derive(Clone)]
pub struct EndpointAction {
    pub title: &'static str,
    pub run: fn(&Endpoint, &Path) -> EndpointOutcome,
}

/// What an endpoint action gives: a place to open (a file made or found,
/// 0-based line), places to choose from (each with a line of text), or
/// something to say.
#[derive(Clone, Debug, PartialEq)]
pub enum EndpointOutcome {
    Open(PathBuf, u32),
    Places(Vec<(PathBuf, u32, String)>),
    Notice(String),
}

static ENDPOINTS: std::sync::RwLock<Vec<Endpoint>> = std::sync::RwLock::new(Vec::new());

/// The project's endpoints as last found (D-914), for other languages
/// (request files' completion and navigation).
pub fn endpoints() -> Vec<Endpoint> {
    ENDPOINTS.read().map(|e| e.clone()).unwrap_or_default()
}

/// Set by the workbench once found.
pub fn set_endpoints(found: Vec<Endpoint>) {
    if let Ok(mut e) = ENDPOINTS.write() {
        *e = found;
    }
}

/// Whether a URL's path (`/todos/42?x=1`) is the endpoint's path
/// (`/todos/{id}`, `/todos/:id`, `/files/*rest`): segment by segment, a
/// parameter matching any one, a wildcard the rest.
pub fn endpoint_matches(pattern: &str, path: &str) -> bool {
    let path = path.split(['?', '#']).next().unwrap_or("");
    let segs = |s: &str| -> Vec<String> {
        s.split('/')
            .filter(|x| !x.is_empty())
            .map(str::to_string)
            .collect()
    };
    let (p, u) = (segs(pattern), segs(path));
    for (i, seg) in p.iter().enumerate() {
        if seg.starts_with('*') || seg.starts_with("{*") {
            return true;
        }
        let Some(have) = u.get(i) else { return false };
        let param = (seg.starts_with('{') && seg.ends_with('}')) || seg.starts_with(':');
        if !param && seg != have {
            return false;
        }
    }
    p.len() == u.len()
}

/// What pasting into files of `extensions` makes of the clipboard's text
/// (D-804): `None` pastes it as it is.
#[derive(Clone)]
pub struct PasteContribution {
    pub extensions: Vec<&'static str>,
    pub convert: fn(&str) -> Option<String>,
}

/// Code of another language in files of `extensions` (S25).
#[derive(Clone)]
pub struct FragmentContribution {
    pub extensions: Vec<&'static str>,
    pub find: fn(&str) -> Vec<Fragment>,
}

/// One piece of another language's code in a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fragment {
    /// Its text (bytes), whole lines, the last `\n` included.
    pub body: std::ops::Range<usize>,
    /// The ending its language's files have (`rs`, `ts`), and its name.
    pub extension: String,
    pub language: String,
    /// The columns of indentation its lines share (a block in a list).
    pub indent: usize,
}

/// A file dropped into a file of `extensions` (S25, IntelliJ's): from the
/// Project view, or from another app.
#[derive(Clone)]
pub struct DropContribution {
    pub extensions: Vec<&'static str>,
    /// What to insert at the drop, or `None` (the file is opened instead).
    pub insert: fn(&DropRequest) -> Option<DropInsert>,
}

/// Where a file was dropped.
pub struct DropRequest<'a> {
    /// The file dropped into, and the project's folder.
    pub doc: &'a Path,
    pub root: &'a Path,
    /// The file dropped.
    pub file: &'a Path,
    pub text: &'a str,
    /// Where (a byte of `text`).
    pub at: usize,
}

/// What a drop inserts: the text, and the file copied first to a place
/// the text names (a picture from outside the project brought in).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DropInsert {
    pub text: String,
    pub copy_to: Option<PathBuf>,
}

/// `file`'s path as a link from `doc` names it: relative, with `/`.
pub fn relative_link(doc: &Path, file: &Path) -> String {
    let from = doc.parent().unwrap_or(doc);
    let a: Vec<_> = from.components().collect();
    let b: Vec<_> = file.components().collect();
    let common = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = Vec::new();
    for _ in common..a.len() {
        parts.push("..".into());
    }
    for c in &b[common..] {
        parts.push(c.as_os_str().to_string_lossy().into_owned());
    }
    parts.join("/")
}

/// A free name for `file` in `dir`: its own, else `name-1.ext`, `name-2.ext`…
pub fn free_name(dir: &Path, file: &Path) -> PathBuf {
    let name = file.file_name().map(PathBuf::from).unwrap_or_default();
    let first = dir.join(&name);
    if !first.exists() {
        return first;
    }
    let stem = file
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = file
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (1..)
        .map(|i| dir.join(format!("{stem}-{i}{ext}")))
        .find(|p| !p.exists())
        .expect("a free name")
}

/// A toolbar in each editor of files of `extensions` (D-803, D-832), as
/// IntelliJ's in a request file's editor: its items for a file and the
/// project's root, asked on a worker thread (they may read the disk)
/// again when the file, the project or the settings change, after a
/// choice, or when a file named in `watch` changes on disk.
#[derive(Clone)]
pub struct EditorToolbarContribution {
    pub extensions: Vec<&'static str>,
    pub items: fn(&Path, &Path) -> Vec<ToolbarItem>,
    /// File names whose changes (anywhere in the project) ask for every
    /// toolbar's items again (a language's configuration files).
    pub watch: Vec<&'static str>,
}

/// An editor toolbar's button or choice (D-803).
#[derive(Clone)]
pub struct ToolbarItem {
    pub title: String,
    pub icon: Option<fn() -> oxide_render::Icon>,
    /// Its tooltip.
    pub tip: String,
    pub click: ToolbarClick,
}

/// What a toolbar item does.
#[derive(Clone)]
pub enum ToolbarClick {
    /// Run a configuration, as its ▶ would: its type, name and values.
    Run(crate::profile::RunRequest),
    /// Perform an action (one of the language's editor commands).
    Action(oxide_ui::kit::Action),
    /// Open a file, made with this text if it isn't there.
    Open(PathBuf, String),
    /// Choose one of `options` from a menu (`title` is the item's label,
    /// the selected option shown after it): `choose(file, project root,
    /// option)`.
    Choice {
        options: Vec<String>,
        selected: usize,
        choose: fn(&Path, &Path, &str),
    },
}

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
    /// A line comment with a closing part (S19: Markdown's `[//]: # (`
    /// and `)`), for ⌘/ before `line` and `block`.
    pub line_wrap: Option<(&'static str, &'static str)>,
}

/// What types in pairs in a language's files (D-583), for those whose
/// aren't the usual `()`, `[]`, `{}` and `"` (`Pairs::code`, what any
/// file a grammar highlights gets): single quotes, backticks, or nothing;
/// and its own typing before them (raw strings' delimiters, say).
#[derive(Clone)]
pub struct PairsContribution {
    pub extensions: Vec<&'static str>,
    pub brackets: Vec<(char, char)>,
    pub quotes: Vec<char>,
    pub typed: Option<oxide_text::TypedHook>,
}

impl PairsContribution {
    /// The usual brackets with these quotes.
    pub fn quotes(extensions: Vec<&'static str>, quotes: &[char]) -> Self {
        Self {
            extensions,
            brackets: oxide_text::Pairs::code().brackets,
            quotes: quotes.to_vec(),
            typed: None,
        }
    }

    /// With the language's own typing, tried first.
    pub fn with_typed(mut self, typed: oxide_text::TypedHook) -> Self {
        self.typed = Some(typed);
        self
    }

    /// Nothing types in pairs (diffs, tables).
    pub fn none(extensions: Vec<&'static str>) -> Self {
        Self {
            extensions,
            brackets: Vec::new(),
            quotes: Vec::new(),
            typed: None,
        }
    }
}

/// A language's own keys for files of `extensions` (D-674): made from
/// the settings (its Smart Keys), again when they change; `None` from
/// `make` when they're all off.
#[derive(Clone)]
pub struct KeysContribution {
    pub extensions: Vec<&'static str>,
    pub make: fn(&crate::settings::Settings) -> Option<oxide_text::KeyHook>,
}

/// Tables in a language's files (D-1092, D-1095), as IntelliJ's Markdown
/// tables: `make` gives the finder and what's shown (cells lined up in the
/// view, markers) for the settings, on open and again when they change
/// (`None`: nothing). A marker clicked puts the caret in the cell it
/// stands for and shows a toolbar of the language's actions over it
/// (those that apply now): `column_actions` for a column's, `row_actions`
/// for a row's (groups, separated). Double-clicked, it performs
/// `column_select` or `row_select` instead.
#[derive(Clone)]
pub struct TablesContribution {
    pub extensions: Vec<&'static str>,
    pub make: fn(
        &crate::settings::Settings,
    ) -> Option<(oxide_editor::TableFinder, oxide_editor::TableOptions)>,
    pub column_actions: Vec<Vec<TableAction>>,
    pub row_actions: Vec<Vec<TableAction>>,
    pub column_select: &'static str,
    pub row_select: &'static str,
}

/// A table marker's toolbar button (D-1095): its action, title and icon.
#[derive(Clone, Copy)]
pub struct TableAction {
    pub action: &'static str,
    pub title: &'static str,
    pub icon: fn() -> oxide_render::Icon,
}

/// The language's tables for `path` (D-1092), as its settings have them.
pub fn tables_for(
    tables: &[TablesContribution],
    path: &Path,
    settings: &crate::settings::Settings,
) -> (
    Option<oxide_editor::TableFinder>,
    oxide_editor::TableOptions,
) {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
    match tables
        .iter()
        .find(|t| t.extensions.contains(&ext))
        .and_then(|t| (t.make)(settings))
    {
        Some((f, o)) => (Some(f), o),
        None => (None, oxide_editor::TableOptions::default()),
    }
}

/// What an editor command is given (D-675): the file, its text, the
/// selection (bytes; empty: the caret), the clipboard's text and the
/// settings.
pub struct CommandCx<'a> {
    pub path: &'a Path,
    /// The project's folder (the window's).
    pub root: &'a Path,
    pub text: &'a str,
    pub selection: std::ops::Range<usize>,
    pub clipboard: Option<String>,
    pub settings: &'a crate::settings::Settings,
}

/// What an editor command does (D-675): edits (byte ranges of the text
/// it was given, not overlapping) and the selections after them (bytes
/// in the new text; the first is the primary; empty: the caret where it
/// was).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CommandEdit {
    pub edits: Vec<(std::ops::Range<usize>, String)>,
    pub selections: Vec<std::ops::Range<usize>>,
}

/// A field of a form a command asks to be filled first (D-676): its
/// label and starting value; a checkbox's is `"true"` or `"false"`.
#[derive(Clone, Debug, PartialEq)]
pub struct FormField {
    pub label: &'static str,
    pub value: String,
    pub toggle: bool,
}

/// A command's form's fields, for the text and selection.
pub type FormFields = fn(&CommandCx) -> Vec<FormField>;

/// A [`CommandRun::FormFiles`] answer: the edit and the files to write,
/// or why not.
pub type FilesAnswer = Result<(CommandEdit, Vec<NewFile>), String>;

/// A file a command writes (S25): never over one that's there unless
/// `replace`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NewFile {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub replace: bool,
}

impl NewFile {
    /// A new file of `text`.
    pub fn text(path: PathBuf, text: String) -> Self {
        Self {
            path,
            bytes: text.into_bytes(),
            replace: false,
        }
    }
}

/// How an editor command runs (D-675).
#[derive(Clone, Copy)]
pub enum CommandRun {
    /// At once: its edit, or `None` where it doesn't apply.
    Edit(fn(&CommandCx) -> Option<CommandEdit>),
    /// After a rows × columns picker (a table's size).
    Grid(fn(&CommandCx, usize, usize) -> Option<CommandEdit>),
    /// After a form (an image's path, alt text and size): the values in
    /// the fields' order.
    Form(
        &'static str,
        FormFields,
        fn(&CommandCx, &[String]) -> Option<CommandEdit>,
    ),
    /// A choice of several (a heading's level): their titles, the one
    /// that applies now, and the edit for the one chosen.
    Choice(
        fn(&CommandCx) -> (Vec<&'static str>, Option<usize>),
        fn(&CommandCx, usize) -> Option<CommandEdit>,
    ),
    /// Text put on the clipboard (D-804: a request as a cURL command),
    /// with the status bar's word for it, or why it can't be.
    Copy(fn(&CommandCx) -> Result<(String, String), String>),
    /// The file shown in the web browser through the built-in web server
    /// (D-907: Open in Browser), saved first.
    Browse,
    /// Another file shown so (S19: a script's page, found by the
    /// language), or why there's none.
    BrowsePage(fn(&CommandCx) -> Result<PathBuf, String>),
    /// A code action kind's fixes applied (D-910: Fix ESLint Problems,
    /// `source.fixAll.eslint`), from the servers that offer it.
    Fix(&'static str),
    /// Code posted to a service that shares it (S21: Share in Playground),
    /// after you've seen what and where: its link given back.
    Share(ShareRun),
    /// After a form, an edit and new files (S25: Extract Include File):
    /// each file's path and text (never over one that's there), or why
    /// not.
    FormFiles(
        &'static str,
        FormFields,
        fn(&CommandCx, &[String]) -> FilesAnswer,
    ),
    /// Something done at once, its outcome said in the status bar (S26:
    /// Forget OAuth 2.0 Tokens).
    Notice(fn(&CommandCx) -> String),
}

/// A share's service and how to post to it (S21).
#[derive(Clone, Copy)]
pub struct ShareRun {
    /// Where it goes, as the confirmation says it: "the Rust Playground
    /// (play.rust-lang.org), as a public GitHub gist".
    pub service: &'static str,
    /// What's posted: the selection, else the file (or why not).
    pub what: fn(&CommandCx) -> Result<String, String>,
    /// Post it (on a worker): the link to it.
    pub post: fn(String) -> Result<String, String>,
}

/// One of a language's editor commands (D-675).
#[derive(Clone)]
pub struct EditorCommand {
    pub action: oxide_ui::kit::Action,
    pub title: &'static str,
    /// Its keys (IntelliJ's, macOS keymap), tried before what else they
    /// do; in other files they do that.
    pub keys: Option<&'static str>,
    pub icon: Option<fn() -> oxide_render::Icon>,
    /// In the floating toolbar over a selection, and where: commands with
    /// the same group sit together, groups apart.
    pub toolbar: Option<u8>,
    /// In the Insert popup (Generate, ⌘N).
    pub insert: bool,
    pub run: CommandRun,
    /// Whether it applies at the selection, for menus and the toolbar
    /// (`None`: always).
    pub applies: Option<fn(&CommandCx) -> bool>,
    /// Its place in the menus (S25).
    pub menu: CommandMenu,
}

/// Where a language's command is in the menus, besides Find Action.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CommandMenu {
    #[default]
    None,
    /// A refactoring (Extract Include File): the Refactor menus and
    /// Refactor This.
    Refactor,
    /// File ▸ Export (a document exported to another format).
    Export,
}

/// A language's editor commands, for files of `extensions` (D-675).
#[derive(Clone)]
pub struct CommandsContribution {
    pub extensions: Vec<&'static str>,
    pub commands: Vec<EditorCommand>,
    /// The setting that hides the floating toolbar (IntelliJ's Advanced
    /// Settings ▸ Markdown ▸ Hide floating toolbar).
    pub hide_toolbar: Option<&'static str>,
}

/// The language's own keys for `path` (D-674).
pub fn key_hook_for(
    keys: &[KeysContribution],
    path: &Path,
    settings: &crate::settings::Settings,
) -> Option<oxide_text::KeyHook> {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
    keys.iter()
        .find(|k| k.extensions.contains(&ext))
        .and_then(|k| (k.make)(settings))
}

/// The language's own typing for `path` (D-583), unless the Smart Keys
/// settings turn quotes off.
pub fn typed_hook_for(
    pairs: &[PairsContribution],
    path: &Path,
    settings: &crate::settings::Settings,
) -> Option<oxide_text::TypedHook> {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
    settings
        .bool("editor.smart_keys.pair_quotes")
        .then_some(())?;
    pairs
        .iter()
        .find(|c| c.extensions.contains(&ext))?
        .typed
        .clone()
}

/// A request of a language's server's own (D-595), as an action: its
/// method, its params from the document's URI and the caret's place (line,
/// UTF-16 column), and what to make of the answer. rust-analyzer's Expand
/// Macro and external documentation are two.
#[derive(Clone)]
pub struct ServerRequest {
    pub extensions: Vec<&'static str>,
    pub action: oxide_ui::kit::Action,
    pub title: &'static str,
    pub keys: Option<&'static str>,
    pub method: &'static str,
    pub params: fn(&str, (u32, u32)) -> serde_json::Value,
    pub answer: fn(&serde_json::Value) -> ServerAnswer,
}

/// What a [`ServerRequest`]'s answer shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerAnswer {
    /// Markdown in a popup at the caret.
    Markdown(String),
    /// A page to open in the browser.
    Open(String),
    /// A message for the status bar (nothing found).
    Nothing(String),
}

/// The usual params: the document and the caret's place.
pub fn position_params(uri: &str, at: (u32, u32)) -> serde_json::Value {
    serde_json::json!({
        "textDocument": { "uri": uri },
        "position": { "line": at.0, "character": at.1 },
    })
}

/// Change Signature (D-603, D-610): a language's whole refactoring, as
/// RustRover's: where the function is, what it is, the dialog's checks and
/// signature text, the conflicts, and the new texts of the files changed.
/// The platform finds the usages (the language server's references) and
/// runs the dialog.
#[derive(Clone, Debug)]
pub struct SignatureContribution {
    pub extensions: Vec<&'static str>,
    /// What the caret at a byte is on: a function, a call of one, or
    /// neither.
    pub target: fn(&str, usize) -> Option<SigTarget>,
    /// The function whose name is at a byte, as the dialog starts.
    pub read: fn(&str, usize) -> Option<SignatureInfo>,
    /// The dialog's check: the first problem, verbatim, or none.
    pub validate: fn(&SignatureConfig) -> Option<String>,
    /// The signature as it would read (the dialog's preview).
    pub signature: fn(&SignatureInfo, &SignatureConfig) -> String,
    /// Problems to confirm before changing (names, visibility).
    pub conflicts: fn(&SignatureChange) -> Vec<String>,
    /// The files changed: each one's new text.
    pub change: fn(&SignatureChange) -> Vec<(PathBuf, String)>,
    /// The type fields' completion (D-648): the types whose names start
    /// with the word typed, seen from the function (its file, text and
    /// name's byte), each with its path when it isn't in scope there
    /// (picking it imports that), else none.
    pub types: Option<TypesAt>,
    /// Introduce Parameter (D-912): for the selection (bytes) in a file's
    /// text, the function's name's byte, the parameter to add (its
    /// `default` what callers pass), and the edit replacing the selection
    /// (its range, the parameter's name).
    pub introduce: Option<Introduce>,
}

/// A language's Introduce Parameter (D-912).
pub type Introduce = fn(
    &Path,
    &str,
    std::ops::Range<usize>,
) -> Option<(usize, SigParam, std::ops::Range<usize>, String)>;

/// The types for the word typed, seen from a function (its file, text and
/// name's byte).
pub type TypesAt = fn(&Path, &str, usize, &str) -> Vec<TypeCandidate>;

/// A type the type fields offer (D-648).
#[derive(Clone, Debug, PartialEq)]
pub struct TypeCandidate {
    pub name: String,
    /// Its path to import (`crate::foo::S`) when it isn't in scope.
    pub path: Option<String>,
    /// What it is (`struct`, `enum`, `trait`, `type`, a primitive).
    pub kind: String,
}

/// What the caret is on, for Change Signature.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SigTarget {
    /// A function: its name's byte.
    Function(usize),
    /// A call: the callee's name's byte (resolved by the server).
    Call(usize),
}

/// A function as Change Signature reads it (D-610).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignatureInfo {
    pub config: SignatureConfig,
    /// The receiver as written (`&self`), kept first and not a row.
    pub receiver: Option<String>,
    /// Visibility can change (not in a trait or a trait's impl).
    pub allows_visibility: bool,
    /// In a trait's impl: (trait's name), for asking about the trait's
    /// method.
    pub implements: Option<String>,
    /// In a trait (its impls change too).
    pub in_trait: bool,
    /// Parameters with conditional-compilation attributes: their bytes,
    /// to refuse when one is disabled.
    pub cfg_params: Vec<std::ops::Range<usize>>,
    /// For the preview: its type parameters (`<T, U>`) and their where
    /// clause (` where T: Clone`), as written; empty if none.
    pub generics: String,
    pub where_clause: String,
    /// The language has `unsafe` functions (the dialog's Unsafe box).
    pub allows_unsafe: bool,
}

/// A signature as the dialog edits it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SignatureConfig {
    pub name: String,
    /// As written (`pub(crate)`); empty: none.
    pub visibility: String,
    /// As written; empty: none (unit).
    pub ret: String,
    pub is_async: bool,
    pub is_unsafe: bool,
    pub params: Vec<SigParam>,
    /// Items picked from the type fields' completion (D-648), by the path
    /// to import them by (`crate::foo::S`): imported where the function
    /// is, as RustRover's fields resolve what was picked.
    pub imports: Vec<String>,
}

/// A parameter row.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SigParam {
    /// Which original parameter it was; `None`: added.
    pub origin: Option<usize>,
    pub pattern: String,
    pub ty: String,
    /// What calls pass for an added one (empty: an empty slot).
    pub default: String,
}

/// One change to make (D-610): the function (file, text, name's byte),
/// its implementations if it's a trait's, the usages (file, text, the
/// name's bytes), the signature before and after, and the inactive code
/// (file, bytes) the conflicts skip.
#[derive(Clone, Debug)]
pub struct SignatureChange {
    pub function: (PathBuf, String, usize),
    pub impls: Vec<(PathBuf, String, usize)>,
    pub usages: Vec<(PathBuf, String, std::ops::Range<usize>)>,
    pub before: SignatureConfig,
    pub after: SignatureConfig,
    pub inactive: Vec<(PathBuf, std::ops::Range<usize>)>,
}

/// The language's Change Signature for `path`, if it has one.
pub fn signature_for(sigs: &[SignatureContribution], path: &Path) -> Option<SignatureContribution> {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
    sigs.iter().find(|c| c.extensions.contains(&ext)).cloned()
}

/// Move (F6, D-611): moving a module's items to another file, by the
/// language (RustRover's Move Module Items).
#[derive(Clone, Debug)]
pub struct MoveContribution {
    pub extensions: Vec<&'static str>,
    /// The items a Move starts with: those the selections touch, or the
    /// one at each caret (or just before it), as first bytes.
    pub items_at: fn(&str, &[std::ops::Range<usize>]) -> Vec<usize>,
    /// For the dialog: the items of the module holding byte `at`, a type
    /// or trait grouped with its impls.
    pub items_in: fn(&str, usize) -> Vec<MoveNode>,
    /// The byte of an item's name (for its references), if it has one.
    pub name_at: fn(&str, usize) -> Option<usize>,
    /// A file to move to that doesn't exist yet: the files' texts that
    /// make it and declare it (its own among them).
    pub new_target: NewTarget,
    /// The move: problems to confirm, and each changed file's new text.
    pub plan: fn(&MoveRequest) -> Result<MoveOutcome, String>,
    /// Moving files and folders in the Project tool window (D-612): the
    /// dialog's title.
    pub files_title: &'static str,
    /// Whether the language moves these files and folders itself: what
    /// moves with them, and the declarations to find references to. None
    /// if it doesn't (they move as any file does).
    pub files_start: FilesStart,
    /// The move of files and folders: a question to ask first, problems to
    /// confirm, the files' new texts and the moves.
    pub plan_files: fn(&MoveFilesRequest) -> Result<MoveFilesOutcome, String>,
    /// Any other move of files (D-649): the language's files whose
    /// references to files (paths in its source) follow, by their paths
    /// before the moves, and their new texts.
    pub file_refs: Option<FileRefs>,
}

/// What a move of files does to a language's references to files.
pub type FileRefs =
    fn(&[(PathBuf, PathBuf)], &dyn Fn(&Path) -> Option<String>) -> Vec<(PathBuf, String)>;

/// Whether a language moves files and folders itself (D-612): given
/// them and the files' texts, what moves.
pub type FilesStart = fn(&[PathBuf], &dyn Fn(&Path) -> Option<String>) -> Option<MoveFilesStart>;

/// Files and folders a language moves (D-612): all that moves (a file
/// takes its folder of submodules along), and the declarations (file, the
/// byte of the name) whose references the move needs.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveFilesStart {
    pub elements: Vec<PathBuf>,
    pub decls: Vec<(PathBuf, usize)>,
}

/// A move of files and folders (D-612): what was chosen, the folder to
/// move it to, whether to search for references, the files' texts, and
/// the references the server found to a declaration (by its file and
/// name's byte).
pub struct MoveFilesRequest<'a> {
    pub paths: Vec<PathBuf>,
    pub target: PathBuf,
    pub search: bool,
    pub read: &'a dyn Fn(&Path) -> Option<String>,
    pub refs: &'a MoveRefs<'a>,
}

/// What a move of files and folders would do (D-612): a question to ask
/// first (yes: only the moves), the problems found, each changed file's
/// text (by its path before the move), and the moves (from, to).
#[derive(Clone, Debug, Default)]
pub struct MoveFilesOutcome {
    pub question: Option<String>,
    pub conflicts: Vec<String>,
    pub files: Vec<(PathBuf, String)>,
    pub moves: Vec<(PathBuf, PathBuf)>,
}

/// Makes Move's new target file (D-611).
pub type NewTarget =
    fn(&Path, &dyn Fn(&Path) -> Option<String>) -> Result<Vec<(PathBuf, String)>, String>;

/// A row of Move's dialog: an item (its label and first byte), or a group
/// ("struct Foo and impls") of items.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveNode {
    pub label: String,
    pub at: Option<usize>,
    pub children: Vec<(String, usize)>,
}

/// What Move knows (D-611): the items' file and their first bytes, the
/// file to move them to, the files' texts, and the references to an item
/// (by its file and name's byte) the server found: each one's file and
/// bytes.
pub struct MoveRequest<'a> {
    pub source: PathBuf,
    pub items: Vec<usize>,
    pub target: PathBuf,
    pub read: &'a dyn Fn(&Path) -> Option<String>,
    pub refs: &'a MoveRefs<'a>,
}

/// The references to an item, by its file and name's byte: each one's
/// file and bytes.
pub type MoveRefs<'a> = dyn Fn(&Path, usize) -> Vec<(PathBuf, std::ops::Range<usize>)> + 'a;

/// What a move would do: the problems found, each changed file's text.
#[derive(Clone, Debug, Default)]
pub struct MoveOutcome {
    pub conflicts: Vec<String>,
    pub files: Vec<(PathBuf, String)>,
}

/// The language's Move for `path`, if it has one.
pub fn move_for(moves: &[MoveContribution], path: &Path) -> Option<MoveContribution> {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
    moves.iter().find(|c| c.extensions.contains(&ext)).cloned()
}

/// Optimize Imports in a language's files (D-593): the title of the code
/// action its server offers for the whole file that does it (a quick fix
/// removing unused imports), for servers without `source.organizeImports`.
#[derive(Clone, Debug)]
pub struct ImportsContribution {
    pub extensions: Vec<&'static str>,
    pub title: &'static str,
    /// How its server's actions that add one import are titled, by
    /// prefix (auto-import, D-601; empty: none). Names to import are the
    /// semantic tokens the language maps to `error.unresolved`.
    pub add: &'static [&'static str],
    /// Diagnostic codes that mean a name isn't found (S25: TypeScript's
    /// 2304, "Cannot find name"): their ranges are names to import too,
    /// for servers that don't mark them as tokens.
    pub unresolved_codes: &'static [&'static str],
    /// The language's own removal of unused imports, for when its server
    /// offers no `title` action (D-1076: Rust Glancer).
    pub unused: Option<UnusedImports>,
}

/// A language's own removal of unused imports (D-1076): the diagnostics
/// with `codes` mark them (their ranges and messages), and `remove` gives
/// the edits that take them out of the file's text (byte ranges).
#[derive(Clone, Copy, Debug)]
pub struct UnusedImports {
    pub codes: &'static [&'static str],
    pub remove: fn(&str, &[ByteEdit]) -> Vec<ByteEdit>,
}

/// A byte range of a file's text and what it becomes (or a diagnostic's
/// range and message).
pub type ByteEdit = (std::ops::Range<usize>, String);

/// `path`'s language's own removal of unused imports, if it has one.
pub fn unused_imports(imports: &[ImportsContribution], path: &Path) -> Option<UnusedImports> {
    let ext = file_ext(path)?;
    imports
        .iter()
        .find(|i| i.extensions.contains(&ext.as_str()))
        .and_then(|i| i.unused)
}

/// `path`'s language's not-found diagnostic codes (S25).
pub fn unresolved_codes(imports: &[ImportsContribution], path: &Path) -> &'static [&'static str] {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
    imports
        .iter()
        .find(|c| c.extensions.contains(&ext))
        .map_or(&[], |c| c.unresolved_codes)
}

/// The prefixes of `path`'s language's add-an-import actions (D-601).
pub fn import_titles(imports: &[ImportsContribution], path: &Path) -> &'static [&'static str] {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
    imports
        .iter()
        .find(|c| c.extensions.contains(&ext))
        .map_or(&[], |c| c.add)
}

/// The title Optimize Imports looks for in `path`'s server's actions, if
/// its language names one (else the standard kind).
pub fn imports_title(imports: &[ImportsContribution], path: &Path) -> Option<&'static str> {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
    imports
        .iter()
        .find(|c| c.extensions.contains(&ext))
        .map(|c| c.title)
}

/// Code the colour scheme editor shows its preview on (D-592): the name
/// its grammar answers to (for highlighting), a title, and the code.
#[derive(Clone, Debug)]
pub struct SchemeDemo {
    pub language: &'static str,
    pub title: &'static str,
    pub text: &'static str,
}

/// How a language's statements end (D-587), for Complete Current
/// Statement: the character ending one (`;`, or none), and the words
/// starting a statement that takes a block.
#[derive(Clone, Debug)]
pub struct StatementsContribution {
    pub extensions: Vec<&'static str>,
    pub end: Option<char>,
    pub blocks: Vec<&'static str>,
}

/// How `path`'s statements end (D-587): its language's say, else none.
pub fn statements_for(
    contributions: &[StatementsContribution],
    path: &Path,
) -> oxide_text::Statements {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
    contributions
        .iter()
        .find(|c| c.extensions.contains(&ext))
        .map(|c| oxide_text::Statements {
            end: c.end,
            blocks: c.blocks.iter().map(|b| b.to_string()).collect(),
        })
        .unwrap_or_default()
}

/// What types in pairs in `path` (D-583): its language's say, else the
/// usual ones where a grammar highlights it (`highlighted`), else none;
/// then what the Smart Keys settings leave on.
pub fn pairs_for(
    pairs: &[PairsContribution],
    path: &Path,
    highlighted: bool,
    settings: &crate::settings::Settings,
) -> oxide_text::Pairs {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
    let mut p = match pairs.iter().find(|c| c.extensions.contains(&ext)) {
        Some(c) => oxide_text::Pairs {
            brackets: c.brackets.clone(),
            quotes: c.quotes.clone(),
            surround: true,
        },
        None if highlighted => oxide_text::Pairs::code(),
        None => oxide_text::Pairs::default(),
    };
    if !settings.bool("editor.smart_keys.pair_brackets") {
        p.brackets.clear();
    }
    if !settings.bool("editor.smart_keys.pair_quotes") {
        p.quotes.clear();
    }
    p.surround = settings.bool("editor.smart_keys.surround");
    p
}

/// Files a language owns that their extension doesn't say (D-396), as
/// IntelliJ's file name patterns and hashbang detection: each is treated
/// as a file with `extension` by everything that goes by extensions
/// (highlighting, comments, the language server, run markers…).
#[derive(Clone, Debug, Default)]
pub struct FileTypeContribution {
    pub extension: &'static str,
    /// File names (`.bashrc`, `PKGBUILD`); one `*` matches any run of
    /// characters (`Dockerfile.*`, `.env.*`, `tsconfig.*.json`).
    pub names: Vec<&'static str>,
    /// For a file with no extension: the program its `#!` line runs
    /// (`#!/bin/bash`, `#!/usr/bin/env zsh`: `bash`, `zsh`).
    pub interpreters: Vec<&'static str>,
}

/// Whether file name `name` matches `pattern` (one `*` at most).
pub fn name_matches(pattern: &str, name: &str) -> bool {
    match pattern.split_once('*') {
        None => pattern == name,
        Some((pre, post)) => {
            name.len() >= pre.len() + post.len() && name.starts_with(pre) && name.ends_with(post)
        }
    }
}

impl FileTypeContribution {
    fn owns(&self, name: &str) -> bool {
        self.names.iter().any(|p| name_matches(p, name))
    }
}

/// The file types contributed, and what files' first lines said.
#[derive(Default)]
struct FileTypes {
    types: Vec<FileTypeContribution>,
    by_first_line: std::collections::HashMap<std::path::PathBuf, &'static str>,
    /// Override File Type (D-734): a file treated as having this
    /// extension, whatever its name says.
    overrides: std::collections::HashMap<std::path::PathBuf, String>,
    /// The languages' file types to choose from: a title and the
    /// extension it stands for.
    choices: Vec<(String, &'static str)>,
}

/// Override File Type (D-734), IntelliJ's: `path` treated as a file with
/// extension `ext` by everything that goes by extensions; `None` reverts.
pub fn set_file_type_override(path: &Path, ext: Option<String>) {
    let mut g = FILE_TYPES.write().unwrap_or_else(|e| e.into_inner());
    let t = g.get_or_insert_with(FileTypes::default);
    match ext {
        Some(e) => {
            t.overrides.insert(path.to_path_buf(), e);
        }
        None => {
            t.overrides.remove(path);
        }
    }
}

/// The extension `path` is overridden to (D-734), if it is.
pub fn file_type_override(path: &Path) -> Option<String> {
    let g = FILE_TYPES.read().unwrap_or_else(|e| e.into_inner());
    g.as_ref()?.overrides.get(path).cloned()
}

/// Every overridden file (D-734), to keep with the project.
pub fn file_type_overrides() -> Vec<(std::path::PathBuf, String)> {
    let g = FILE_TYPES.read().unwrap_or_else(|e| e.into_inner());
    g.as_ref()
        .map(|t| {
            let mut v: Vec<_> = t
                .overrides
                .iter()
                .map(|(p, e)| (p.clone(), e.clone()))
                .collect();
            v.sort();
            v
        })
        .unwrap_or_default()
}

/// The file types Override File Type offers (D-734): each language's
/// highlighted kinds of file, by title, with the extension each stands
/// for; sorted by title.
pub fn file_type_choices() -> Vec<(String, &'static str)> {
    let g = FILE_TYPES.read().unwrap_or_else(|e| e.into_inner());
    let mut v = g.as_ref().map(|t| t.choices.clone()).unwrap_or_default();
    v.sort_by_key(|(t, _)| t.to_lowercase());
    v
}

/// The languages' file types to choose from (D-734): a language with one
/// highlighted kind of file by its name, one with several (C and C++) by
/// each grammar's own name.
/// Each language's Code Style page (S23, IntelliJ's per-language Tabs
/// and Indents and Wrapping): its settings' key prefix and its files'
/// extensions.
static CODE_STYLES: std::sync::RwLock<Vec<(&'static str, Vec<&'static str>)>> =
    std::sync::RwLock::new(Vec::new());

/// Leaked once per language: setting keys are `&'static str`.
fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

/// The Code Style page of a language with files of its own (S23): Indent
/// with, Indent size and Hard wrap at, each "as Code Style says" until
/// set. Registers the language's extensions for [`code_style_of`].
pub fn code_style_settings(
    id: &'static str,
    name: &'static str,
    grammars: &[GrammarContribution],
) -> Vec<crate::settings::SettingDef> {
    use crate::settings::SettingDef;
    let exts: Vec<&'static str> = grammars
        .iter()
        .flat_map(|g| g.extensions.iter().copied())
        .collect();
    if exts.is_empty() {
        return Vec::new();
    }
    let prefix = leak(format!("code_style.{id}"));
    {
        let mut all = CODE_STYLES.write().unwrap_or_else(|e| e.into_inner());
        if all.iter().any(|(p, _)| *p == prefix) {
            return Vec::new();
        }
        all.push((prefix, exts));
    }
    // A page's path is split at `/`: a name with one ("C/C++") would make a
    // page inside a page (D-1047).
    let page = leak(format!("Editor/Code Style/{}", name.replace('/', " and ")));
    vec![
        SettingDef::choice(
            leak(format!("{prefix}.indent")),
            "Indent with",
            page,
            &[("", "As in Code Style"), ("spaces", "Spaces"), ("tabs", "Tabs")],
            "",
        )
        .section("Tabs and Indents")
        .per_project()
        .help("This language's files' indent, over Editor ▸ Code Style's. A file's own (when it has one and detection is on) and EditorConfig's still come first."),
        SettingDef::int(
            leak(format!("{prefix}.indent_size")),
            "Indent size",
            page,
            0,
            0,
            16,
        )
        .section("Tabs and Indents")
        .per_project()
        .help("0: as in Editor ▸ Code Style."),
        SettingDef::int(
            leak(format!("{prefix}.hard_wrap")),
            "Hard wrap at",
            page,
            0,
            0,
            400,
        )
        .section("Wrapping")
        .per_project()
        .help("The right margin's column in this language's files (its guide in the editor, where Fill Paragraph and reformatting wrap). 0: as in Editor ▸ General ▸ Appearance."),
    ]
}

/// The Code Style settings' prefix of the language `path`'s file is in
/// (S23), by its extension or whole name.
pub fn code_style_of(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_string_lossy().to_string();
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    CODE_STYLES
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(_, exts)| {
            exts.iter()
                .any(|x| *x == name || ext.as_deref().is_some_and(|e| e.eq_ignore_ascii_case(x)))
        })
        .map(|(p, _)| *p)
}

fn register_choices(name: &'static str, grammars: &[GrammarContribution]) {
    let kinds: Vec<&GrammarContribution> = grammars
        .iter()
        .filter(|g| !g.extensions.is_empty())
        .collect();
    let mut g = FILE_TYPES.write().unwrap_or_else(|e| e.into_inner());
    let t = g.get_or_insert_with(FileTypes::default);
    for k in &kinds {
        let title = if kinds.len() == 1 {
            name.to_string()
        } else {
            let n = k.names.first().copied().unwrap_or(k.extensions[0]);
            let mut c = n.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        };
        if !t.choices.iter().any(|(_, e)| *e == k.extensions[0]) {
            t.choices.push((title, k.extensions[0]));
        }
    }
}

static FILE_TYPES: std::sync::RwLock<Option<FileTypes>> = std::sync::RwLock::new(None);

/// The languages' file types (D-396), for [`file_ext`]. Languages are
/// always active, so types are only added (one already known by its
/// extension and names isn't added twice).
pub fn register_file_types(types: Vec<FileTypeContribution>) {
    let mut g = FILE_TYPES.write().unwrap_or_else(|e| e.into_inner());
    let known = &mut g.get_or_insert_with(FileTypes::default).types;
    for t in types {
        if !known
            .iter()
            .any(|k| k.extension == t.extension && k.names == t.names)
        {
            known.push(t);
        }
    }
}

/// The extension `path` is treated as (D-396): the one its name has as a
/// file type (a name is more specific: `Cargo.lock` is TOML,
/// `tsconfig.json` JSON with comments), else its own, else what its `#!`
/// line said when it was read ([`note_first_line`]).
pub fn file_ext(path: &Path) -> Option<String> {
    let own = path.extension().and_then(|e| e.to_str());
    let name = path.file_name().and_then(|n| n.to_str());
    let g = FILE_TYPES.read().unwrap_or_else(|e| e.into_inner());
    let t = g.as_ref();
    // Overridden (D-734): over everything.
    if let Some(e) = t.and_then(|t| t.overrides.get(path)) {
        return Some(e.clone());
    }
    if let (Some(t), Some(name)) = (t, name)
        && let Some(f) = t.types.iter().find(|f| f.owns(name))
    {
        return Some(f.extension.to_string());
    }
    if let Some(e) = own {
        return Some(e.to_string());
    }
    t?.by_first_line.get(path).map(|e| e.to_string())
}

/// The program a `#!` line runs: `#!/bin/bash` and `#!/usr/bin/env -S
/// zsh -f` give `bash`, `zsh`.
pub fn interpreter(first_line: &str) -> Option<&str> {
    let rest = first_line.strip_prefix("#!")?.trim();
    let mut words = rest.split_whitespace();
    let program = words.next()?;
    let name = program.rsplit('/').next()?;
    if name == "env" {
        return words.find(|w| !w.starts_with('-'));
    }
    Some(name)
}

/// The icon for a file named `name`: a language's for its name, else the
/// platform's for a file known by its name (a license, a lock file;
/// D-1128), else a language's for its extension, else the generic one for
/// its kind. A file type's files go by their type (D-396), but its names
/// are matched as the file is named (`flake.lock`, not `flake.lock.json`).
pub fn icon_for_name(icons: &[FileIcon], name: &str) -> oxide_render::Icon {
    let typed = typed_name(name);
    named_icon(icons, name)
        .or_else(|| (typed != name).then(|| named_icon(icons, &typed)).flatten())
        .or_else(|| oxide_ui::icons::for_file_name(name).cloned())
        .or_else(|| extension_icon(icons, &typed))
        .unwrap_or_else(|| oxide_ui::icons::for_file(&typed).clone())
}

/// The icon for the file at `path`: as [`icon_for_name`], and a file
/// whose `#!` line gave it a type (D-396) by that type.
pub fn icon_for_path(icons: &[FileIcon], path: &Path) -> oxide_render::Icon {
    let name = path
        .file_name()
        .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    match file_ext(path) {
        Some(e) if path.extension().is_none() && typed_name(&name) == name => {
            icon_for_name(icons, &format!("{name}.{e}"))
        }
        _ => icon_for_name(icons, &name),
    }
}

/// `name` as its icon is found (D-396): a file type's file by its name
/// gets the type's extension (`.zshrc` as `.zshrc.zsh`), others as they
/// are.
pub fn typed_name(name: &str) -> std::borrow::Cow<'_, str> {
    let g = FILE_TYPES.read().unwrap_or_else(|e| e.into_inner());
    match g
        .as_ref()
        .and_then(|t| t.types.iter().find(|f| f.owns(name)))
    {
        Some(f) => format!("{name}.{}", f.extension).into(),
        None => name.into(),
    }
}

/// A file was read (D-396): if it has no extension or file type by name,
/// its `#!` line's interpreter may make it one. Kept for [`file_ext`].
pub fn note_first_line(path: &Path, text: &str) {
    if path.extension().is_some() {
        return;
    }
    let Some(program) = interpreter(text.lines().next().unwrap_or("")) else {
        return;
    };
    // `bash5.2`, `python3`: the name without its version.
    let base = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    let mut g = FILE_TYPES.write().unwrap_or_else(|e| e.into_inner());
    let t = g.get_or_insert_with(FileTypes::default);
    let found = t
        .types
        .iter()
        .find(|f| f.interpreters.iter().any(|i| *i == program || *i == base))
        .map(|f| f.extension);
    match found {
        Some(e) => {
            t.by_first_line.insert(path.to_path_buf(), e);
        }
        None => {
            t.by_first_line.remove(path);
        }
    }
}

/// The comment syntax for `path`'s files, from contributions (none if no
/// language says).
pub fn comment_tokens(
    comments: &[CommentContribution],
    path: &Path,
) -> oxide_editor::CommentTokens {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
    comments
        .iter()
        .find(|c| c.extensions.contains(&ext))
        .map(|c| oxide_editor::CommentTokens {
            line: c.line.map(str::to_string),
            block: c.block.map(|(a, b)| (a.to_string(), b.to_string())),
            line_wrap: c.line_wrap.map(|(a, b)| (a.to_string(), b.to_string())),
        })
        .unwrap_or_default()
}

/// An icon for files with these names or extensions.
#[derive(Clone)]
pub struct FileIcon {
    /// File names; one `*` matches any run of characters (`*_test.go`),
    /// as file types' names do.
    pub names: Vec<&'static str>,
    pub extensions: Vec<&'static str>,
    pub icon: oxide_render::Icon,
}

/// The contributed icon for a file named `name`, if any: exact names
/// first, then extensions.
pub fn file_icon(icons: &[FileIcon], name: &str) -> Option<oxide_render::Icon> {
    named_icon(icons, name).or_else(|| extension_icon(icons, name))
}

/// The contributed icon for files named `name`, by name alone.
fn named_icon(icons: &[FileIcon], name: &str) -> Option<oxide_render::Icon> {
    icons
        .iter()
        .find(|i| i.names.iter().any(|p| name_matches(p, name)))
        .map(|i| i.icon.clone())
}

/// The contributed icon for `name`'s extension.
fn extension_icon(icons: &[FileIcon], name: &str) -> Option<oxide_render::Icon> {
    let ext = name.rsplit_once('.').map(|(_, e)| e)?;
    icons
        .iter()
        .find(|i| i.extensions.contains(&ext))
        .map(|i| i.icon.clone())
}

/// A status bar choice for the active file (D-906), IntelliJ's status bar
/// widgets (the JSON schema): shown while its label has something to say.
#[derive(Clone)]
pub struct FileStatus {
    /// What it says for `path`, or `None` to stay out of the status bar
    /// (another language's file).
    pub label: FileLabel,
    /// Its rows for `path`: (value, label), and which is current.
    pub choices: FileChoices,
    /// A row chosen for `path`.
    pub choose: FileChoose,
}

/// A [`FileStatus`]'s label for a file.
pub type FileLabel = Rc<dyn Fn(&crate::settings::Settings, &Path) -> Option<String>>;
/// A [`FileStatus`]'s rows for a file.
pub type FileChoices = Rc<dyn Fn(&crate::settings::Settings, &Path) -> crate::profile::Choices>;
/// A [`FileStatus`]'s choice for a file.
pub type FileChoose = Rc<dyn Fn(&mut crate::settings::Settings, &Path, &str)>;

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
    /// More `initializationOptions` for a server rooted at a folder,
    /// merged over `init_options`, or why it can't start there (D-408: Vue's
    /// server needs the project's own TypeScript). The reason is shown
    /// where "not found" would be, and as a notification.
    pub init_for: Option<InitFor>,
    /// How to install it, for one that can't be fetched (not on npm):
    /// said in a notification when it isn't found (D-408).
    pub install_hint: Option<&'static str>,
    /// Notifications sent once it's initialized, for its root: a server
    /// that loads nothing until it's told what to (D-456: Roslyn's, which
    /// is sent the solution or projects to open).
    pub on_start: Option<OnStart>,
    /// A download it runs on when the machine has no runtime for it
    /// (D-477: JetBrains Runtime for Java's server, without a JDK 25):
    /// `None` when there's one; asked about and fetched like `download`,
    /// after it.
    pub runtime_download: Option<fn() -> Option<ServerDownload>>,
    /// How it learns of files changing on disk (D-478, D-1122).
    pub watch_files: FileWatch,
    /// Downloaded on first use, with the user's consent (D-463): a server
    /// that's no program on the machine but an archive OxIDE fetches into
    /// its cache (IntelliJ's platform for Java, kotlin-lsp). `launch_for`
    /// starts it from [`ServerDownload::dir`] once [`ServerDownload::ready`].
    pub download: Option<ServerDownload>,
    /// Environment variables it's started with (D-463: kotlin-lsp's JVM
    /// options).
    pub env: Vec<(&'static str, &'static str)>,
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
    /// A server that serves beside the language's main one, for the same
    /// files (D-519): a linter's (Ruff beside a type checker), or an older
    /// version's for what the newer lacks. `None`: the main server.
    pub companion: Option<Companion>,
    /// Settings for a server rooted at a folder, merged over `settings`
    /// (D-523: the project's Python interpreter, for pyright to find its
    /// packages). `None` from it: `settings` alone.
    pub settings_for: Option<fn(&Path) -> Option<serde_json::Value>>,
    /// More `workspace/symbol` parameters for Search Everywhere's "Include
    /// non-project items" (D-904), for a server that leaves libraries out
    /// unless asked (rust-analyzer's `searchScope`). `None`: asked as
    /// usual, and whatever it gives outside the project is shown.
    /// A completion item's detail as resolved, turned into what its row
    /// shows (D-1123): a server whose detail is its whole hover line
    /// (TypeScript's `(alias) function f(a: A): R`) gives the parameters
    /// after the label, the type on the right and the kind for its icon.
    /// `None`: the detail's first line on the right.
    pub completion_detail: Option<fn(&str) -> CompletionRow>,
    /// Its icon (an SVG) where Language Services list it (D-1125), when
    /// its language's file icon doesn't say what it is: TypeScript's for
    /// TypeScript's servers, which also serve JavaScript; a linter's own.
    /// `None`: the icon of the first file type it serves.
    pub icon: Option<&'static [u8]>,
    pub library_symbols: Option<serde_json::Value>,
    /// Whether to start it for a project's folder at all (D-910: a linter
    /// or formatter only where the project uses it, by its package or
    /// configuration). `None`: always.
    pub wanted: Option<fn(&Path) -> bool>,
}

/// What a companion server ([`LanguageServer::companion`]) is asked for.
/// Its code actions always join the main server's (the same titles once);
/// it formats a file when the main server can't. It starts only where
/// `root_for` gives a root, and only if it's installed: missing, it's
/// skipped without a word, as an optional extra.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Companion {
    /// Its problems are shown with the main server's (a linter's); off for
    /// one that would repeat them.
    pub diagnostics: bool,
    /// It formats the files, in the main server's place (D-910: Biome,
    /// oxfmt): Reformat and format on save ask it first.
    pub formats: bool,
    /// Its Fix All (D-910: ESLint's, oxlint's, Biome's): asked on save
    /// when its setting is on, and by its Fix … Problems command.
    pub fix_all: Option<FixAll>,
    /// Started only when actions are asked for (⌥Enter, Refactor This),
    /// not with the files (D-1070): one that's only wanted for its actions
    /// and costly to keep (TypeScript 6 beside 7, gigabytes on a large
    /// project). Once asked for, it serves the rest of the run.
    pub on_demand: bool,
    /// What to do when it keeps stopping, after the notice saying so
    /// (D-1070: TypeScript 6 out of memory, and the setting that gives it
    /// more).
    pub when_stopping: Option<&'static str>,
}

impl Companion {
    /// A companion that only lints or types (D-519).
    pub const fn plain(diagnostics: bool) -> Self {
        Self {
            diagnostics,
            formats: false,
            fix_all: None,
            on_demand: false,
            when_stopping: None,
        }
    }

    /// The same, started only when actions are asked for (D-1070).
    pub const fn on_demand(self) -> Self {
        Self {
            on_demand: true,
            ..self
        }
    }

    /// The same, with what to do when it keeps stopping (D-1070).
    pub const fn when_stopping(self, advice: &'static str) -> Self {
        Self {
            when_stopping: Some(advice),
            ..self
        }
    }
}

/// A companion's Fix All (D-910): the code action kind asked for
/// (`source.fixAll.eslint`), and the setting that asks for it on save.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FixAll {
    pub kind: &'static str,
    pub on_save: &'static str,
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
        let ext = file_ext(path);
        self.document_languages
            .iter()
            .find(|(e, _)| Some(*e) == ext.as_deref())
            .map_or(self.language_id, |(_, id)| id)
    }
}

/// A server's program and arguments for its root, if the root chooses
/// them ([`LanguageServer::launch_for`]).
pub type LaunchFor = fn(&Path) -> Option<(String, Vec<String>)>;

/// A server's root for a file without a build system of its own (D-329):
/// the nearest folder above it that's a repository's, else its own folder, so a
/// repository gets one server.
pub fn repository_root(file: &Path) -> Option<PathBuf> {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if crate::git::is_root(d) {
            return Some(d.to_path_buf());
        }
        dir = d.parent();
    }
    file.parent().map(Path::to_path_buf)
}

/// How to start `s` (D-329): its command and arguments; a program with an
/// npm package, from where it's installed, else fetched with the user's
/// package manager (D-408; npx by default).
/// A server's archive, downloaded into the cache (D-463).
#[derive(Clone, Debug)]
pub struct ServerDownload {
    /// Shown in the question: "IntelliJ IDEA Community 2026.3.0.1".
    pub what: &'static str,
    /// Its folder in the cache, named for its version so a newer one is
    /// fetched beside it: `ideaIC-2026.3.0.1`.
    pub folder: &'static str,
    /// The archive for each platform; the first for this machine is used.
    pub files: Vec<DownloadFile>,
    /// Paths in the unpacked folder to delete (parts the server never
    /// uses).
    pub prune: Vec<&'static str>,
}

/// One platform's archive: a `.zip` (or JetBrains' `.sit`, a zip) or a
/// `.tar.gz`, checked against its SHA-256.
#[derive(Clone, Debug)]
pub struct DownloadFile {
    /// `std::env::consts::OS` (`macos`, `linux`, `windows`) or `any`.
    pub os: &'static str,
    /// `std::env::consts::ARCH` (`aarch64`, `x86_64`) or `any`.
    pub arch: &'static str,
    pub url: &'static str,
    /// Its digest in hex: SHA-256, or SHA-512 (128 digits; JetBrains
    /// Runtime's are, D-477).
    pub checksum: &'static str,
    /// Its size, said in the question.
    pub bytes: u64,
}

impl ServerDownload {
    /// The archive for this machine, if there's one.
    pub fn file(&self) -> Option<&DownloadFile> {
        let (os, arch) = (std::env::consts::OS, std::env::consts::ARCH);
        self.files
            .iter()
            .find(|f| (f.os == os || f.os == "any") && (f.arch == arch || f.arch == "any"))
    }

    /// Where it's unpacked (whether or not it's there yet).
    pub fn dir(&self) -> Option<PathBuf> {
        crate::state::data_dir().map(|d| d.join("downloads").join(self.folder))
    }

    /// Downloaded, checked and unpacked: ready to run.
    pub fn ready(&self) -> bool {
        self.dir().is_some_and(|d| d.join(".complete").is_file())
    }
}

/// See [`LanguageServer::on_start`].
pub type OnStart = fn(root: &Path) -> Vec<(&'static str, serde_json::Value)>;

/// See [`LanguageServer::init_for`].
pub type InitFor = fn(root: &Path) -> Result<Option<serde_json::Value>, String>;

/// Send a just-started server its start notifications (`on_start`).
pub fn send_on_start(s: &LanguageServer, client: &oxide_lsp::LspClient, root: &Path) {
    for (method, params) in s.on_start.map(|f| f(root)).unwrap_or_default() {
        client.send_notification(method, params);
    }
}

/// A server's `initializationOptions` at `root`: its own, with
/// `init_for`'s merged over them; or why it can't start there.
pub fn init_options_at(
    s: &LanguageServer,
    root: &Path,
) -> Result<Option<serde_json::Value>, String> {
    match s.init_for.map(|f| f(root)) {
        None | Some(Ok(None)) => Ok(s.init_options.clone()),
        Some(Ok(Some(more))) => Ok(Some(match s.init_options.clone() {
            Some(mut base) => {
                merge(&mut base, &more);
                base
            }
            None => more,
        })),
        Some(Err(why)) => Err(why),
    }
}

/// A server's settings for a root: its own, with `settings_for`'s over
/// them (D-523).
pub fn settings_at(s: &LanguageServer, root: &Path) -> serde_json::Value {
    let mut settings = s.settings.clone();
    if let Some(more) = s.settings_for.and_then(|f| f(root)) {
        merge(&mut settings, &more);
    }
    settings
}

pub fn server_command(s: &LanguageServer, root: &Path) -> oxide_lsp::ServerCommand {
    let mut cmd = server_command_bare(s, root);
    cmd.client_watches = s.watch_files == FileWatch::Registered;
    cmd.env
        .extend(s.env.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    cmd
}

fn server_command_bare(s: &LanguageServer, root: &Path) -> oxide_lsp::ServerCommand {
    if let Some((program, args)) = s.launch_for.and_then(|f| f(root)) {
        return oxide_lsp::ServerCommand {
            program,
            args,
            env: Vec::new(),
            ..Default::default()
        };
    }
    if let Some(program) = s.program_for.and_then(|f| f(&s.command, root)) {
        return oxide_lsp::ServerCommand {
            program,
            args: s.args.iter().map(|a| a.to_string()).collect(),
            env: Vec::new(),
            ..Default::default()
        };
    }
    let args: Vec<String> = s.args.iter().map(|a| a.to_string()).collect();
    if let Some(pkg) = s.npx_package {
        let dirs = crate::agents::program_dirs();
        let fetch = crate::agents::Fetch {
            package: pkg,
            bin: Some(&s.command),
            args: &s.args,
        };
        if let Ok(c) =
            crate::agents::installed_or_fetched(&dirs, &s.command, &s.args, Some(root), &fetch)
        {
            return oxide_lsp::ServerCommand {
                program: c.program,
                args: c.args,
                env: c.env,
                ..Default::default()
            };
        }
    }
    // Installed from Settings ▸ Components (D-570): that one first.
    if let Some(p) = crate::components::program(&s.command) {
        return oxide_lsp::ServerCommand {
            program: p.to_string_lossy().into_owned(),
            args,
            env: Vec::new(),
            ..Default::default()
        };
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
        ..Default::default()
    }
}

/// A completion row as a language reads its server's detail
/// ([`LanguageServer::completion_detail`], D-1123).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CompletionRow {
    /// After the label, muted (`(a: A)`).
    pub label_detail: Option<String>,
    /// Right-aligned (a type); empty for none.
    pub detail: String,
    /// LSP's `CompletionItemKind`, if the detail says better than the item.
    pub kind: Option<u32>,
}

/// How a language server learns of files changing on disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FileWatch {
    /// It watches the disk itself (most servers do, when the client
    /// doesn't offer to).
    #[default]
    Own,
    /// It's told of every project file that changes, without asking
    /// (`workspace/didChangeWatchedFiles`; D-478: a server that doesn't
    /// watch the disk). Excluded folders aren't reported.
    Project,
    /// It's offered to register the files it wants watched, and told of
    /// changes that match them (D-1122: TypeScript 7, whose own watcher
    /// misses packages installed after it started). Changes inside an
    /// excluded folder (`node_modules`) reach it where a registration
    /// names that folder.
    Registered,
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
        register_choices(l.name(), &c.grammars);
        // Its Code Style page (S23).
        all.settings
            .extend(code_style_settings(l.id(), l.name(), &c.grammars));
        all.grammars.extend(c.grammars);
        all.highlighters.extend(c.highlighters);
        all.file_icons.extend(c.file_icons);
        all.new_files.extend(c.new_files);
        all.new_items.extend(c.new_items);
        all.language_servers.extend(c.language_servers);
        all.runnables.extend(c.runnables);
        all.gutter_links.extend(c.gutter_links);
        all.editor_toolbars.extend(c.editor_toolbars);
        all.pastes.extend(c.pastes);
        all.drops.extend(c.drops);
        all.fragments.extend(c.fragments);
        all.postfix.extend(c.postfix);
        all.file_status.extend(c.file_status);
        all.rename_files.extend(c.rename_files);
        all.endpoints.extend(c.endpoints);
        all.endpoint_actions.extend(c.endpoint_actions);
        all.inlays.extend(c.inlays);
        all.hierarchy.extend(c.hierarchy);
        all.intentions.extend(c.intentions);
        all.abbreviations.extend(c.abbreviations);
        all.intention_catalogue
            .extend(c.intention_catalogue.into_iter().map(|mut i| {
                i.language = l.name().to_string();
                i
            }));
        all.inspections.extend(c.inspections);
        all.dictionary.extend(c.dictionary);
        all.symbol_icons.extend(c.symbol_icons);
        all.settings.extend(c.settings);
        all.server_config.extend(c.server_config);
        all.debug_adapters.extend(c.debug_adapters);
        all.project_templates.extend(c.project_templates);
        all.diagrams.extend(c.diagrams);
        all.tables.extend(c.tables);
        all.outlines.extend(c.outlines);
        all.file_types.extend(c.file_types);
        if c.fetcher.is_some() {
            all.fetcher = c.fetcher;
        }
        all.config_types.extend(c.config_types);
        all.comments.extend(c.comments);
        all.shell_commands.extend(c.shell_commands);
        all.pairs.extend(c.pairs);
        all.keys.extend(c.keys);
        all.text_tables.extend(c.text_tables);
        all.commands.extend(c.commands);
        all.statements.extend(c.statements);
        all.scheme_demos.extend(c.scheme_demos);
        all.imports.extend(c.imports);
        all.server_requests.extend(c.server_requests);
        all.signatures.extend(c.signatures);
        all.moves.extend(c.moves);
        all.live_templates.extend(c.live_templates);
        all.previews.extend(c.previews);
        all.shader_previews.extend(c.shader_previews);
        all.docs.extend(c.docs);
        all.components.extend(c.components);
    }
    register_file_types(all.file_types.clone());
    crate::components::register(all.components.clone());
    for s in &all.language_servers {
        crate::components::register_home_dirs(&s.command, &s.home_dirs);
    }
    if let Some(f) = all.fetcher {
        crate::agents::set_fetcher(f);
    }
    all
}

/// The highlighter for `path` from contributions, or plain text.
pub fn highlighter_for(highlighters: &[HighlighterContribution], path: &Path) -> Highlighter {
    let ext = file_ext(path);
    let ext = ext.as_deref().unwrap_or("");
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

    /// A server's action's id (S23), when it gives one: what turns it off.
    #[test]
    fn server_actions_are_known_by_their_id_or_title() {
        let with = serde_json::json!({ "title": "Add explicit type", "data": { "id": "add_explicit_type:RefactorRewrite:0" } });
        assert_eq!(
            server_intention_id(&with).as_deref(),
            Some("add_explicit_type")
        );
        let a = oxide_lsp::CodeAction {
            title: "Import `x`".into(),
            kind: None,
            preferred: false,
            disabled: None,
            edit: None,
            raw: serde_json::json!({ "title": "Import `x`" }),
            server: 0,
        };
        assert_eq!(disabled_key_of_server(&a), "title:Import `x`");
    }

    /// Statement styles by extension (D-587); none for other files.
    #[test]
    fn statements_by_language() {
        let langs = vec![StatementsContribution {
            extensions: vec!["rs"],
            end: Some(';'),
            blocks: vec!["fn", "if"],
        }];
        let rs = statements_for(&langs, Path::new("a.rs"));
        assert_eq!(rs.end, Some(';'));
        assert_eq!(rs.blocks, ["fn", "if"]);
        assert_eq!(
            statements_for(&langs, Path::new("a.txt")),
            oxide_text::Statements::default()
        );
    }

    /// What types in pairs (D-583): a language's own, else the usual
    /// where a grammar highlights the file, else none; the Smart Keys
    /// settings turn brackets, quotes and surrounding off.
    #[test]
    fn pairs_by_language_and_settings() {
        use crate::settings::{Scope, Settings, platform};
        use serde_json::Value;
        let mut settings = Settings::new(platform());
        let langs = vec![PairsContribution::quotes(vec!["py"], &['"', '\''])];
        let py = pairs_for(&langs, Path::new("a.py"), true, &settings);
        assert_eq!(py.quotes, vec!['"', '\'']);
        assert_eq!(py.brackets.len(), 3);
        let rs = pairs_for(&langs, Path::new("a.rs"), true, &settings);
        assert_eq!(rs, oxide_text::Pairs::code());
        assert!(pairs_for(&langs, Path::new("notes.txt"), false, &settings).is_empty());
        settings.set(
            "editor.smart_keys.pair_quotes",
            Some(Value::Bool(false)),
            Scope::Global,
        );
        settings.set(
            "editor.smart_keys.surround",
            Some(Value::Bool(false)),
            Scope::Global,
        );
        let rs = pairs_for(&langs, Path::new("a.rs"), true, &settings);
        assert!(rs.quotes.is_empty() && !rs.surround);
        assert_eq!(rs.brackets.len(), 3);
    }

    /// Files by name and by `#!` (D-396): `.zshrc` and `PKGBUILD` take
    /// their type's extension, an extensionless script its interpreter's,
    /// a file with an extension keeps it.
    #[test]
    fn file_types_by_name_and_hashbang() {
        register_file_types(vec![
            FileTypeContribution {
                extension: "zsh",
                names: vec![".zshrc"],
                interpreters: vec!["zsh"],
            },
            FileTypeContribution {
                extension: "bash",
                names: vec!["PKGBUILD"],
                interpreters: vec!["bash", "sh"],
            },
        ]);
        assert_eq!(file_ext(Path::new("/h/.zshrc")).as_deref(), Some("zsh"));
        assert_eq!(file_ext(Path::new("/p/PKGBUILD")).as_deref(), Some("bash"));
        assert_eq!(file_ext(Path::new("/p/a.rs")).as_deref(), Some("rs"));
        assert_eq!(file_ext(Path::new("/p/deploy")), None, "not read yet");
        assert_eq!(interpreter("#!/bin/bash -e"), Some("bash"));
        assert_eq!(interpreter("#!/usr/bin/env -S zsh -f"), Some("zsh"));
        assert_eq!(interpreter("# not one"), None);
        note_first_line(Path::new("/p/deploy"), "#!/usr/bin/env bash\necho hi\n");
        assert_eq!(file_ext(Path::new("/p/deploy")).as_deref(), Some("bash"));
        note_first_line(Path::new("/p/tool"), "#!/usr/bin/python3\n");
        assert_eq!(file_ext(Path::new("/p/tool")), None, "no language for it");
        // A versioned interpreter is its name.
        note_first_line(Path::new("/p/v"), "#!/bin/sh5.2\n");
        assert_eq!(file_ext(Path::new("/p/v")).as_deref(), Some("bash"));
        assert_eq!(typed_name(".zshrc"), ".zshrc.zsh");
        // A name wins over an extension (a lock file that is TOML).
        register_file_types(vec![FileTypeContribution {
            extension: "toml",
            names: vec!["Build.lock"],
            interpreters: vec![],
        }]);
        assert_eq!(
            file_ext(Path::new("/p/Build.lock")).as_deref(),
            Some("toml")
        );
        assert_eq!(file_ext(Path::new("/p/yarn.lock")).as_deref(), Some("lock"));
        // Patterns.
        assert!(name_matches("Build.*", "Build.dev"));
        assert!(name_matches("tsc.*.json", "tsc.app.json"));
        assert!(!name_matches("tsc.*.json", "tsc.json"));
        assert!(name_matches(".env*", ".env"));
        assert_eq!(typed_name("main.rs"), "main.rs");
    }

    /// Icons (D-1128): a language's names first, matched as the file is
    /// named (with `*`) even when a file type gives it another extension;
    /// then the platform's for files known by name; then extensions.
    #[test]
    fn icons_by_name_then_known_names_then_extension() {
        register_file_types(vec![FileTypeContribution {
            extension: "jsonish",
            names: vec!["seeds.lock", "other.lock"],
            interpreters: vec![],
        }]);
        let svg = |c: &str| {
            oxide_render::Icon::from_svg(
                format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="{c}"/></svg>"#)
                    .as_bytes(),
            )
            .unwrap()
        };
        let (seeds, test, ext, rst) = (svg("#f00"), svg("#0f0"), svg("#00f"), svg("#ff0"));
        let icons = vec![
            FileIcon {
                names: vec!["seeds.lock"],
                extensions: vec![],
                icon: seeds.clone(),
            },
            FileIcon {
                names: vec!["*_test.go"],
                extensions: vec![],
                icon: test.clone(),
            },
            FileIcon {
                names: vec![],
                extensions: vec!["go", "jsonish"],
                icon: ext.clone(),
            },
            FileIcon {
                names: vec![],
                extensions: vec!["rst"],
                icon: rst.clone(),
            },
        ];
        assert_eq!(icon_for_name(&icons, "seeds.lock"), seeds);
        assert_eq!(icon_for_name(&icons, "parse_test.go"), test);
        assert_eq!(icon_for_name(&icons, "parse.go"), ext);
        // Typed by name, but a lock file: the platform's lock.
        assert_eq!(
            &icon_for_name(&icons, "other.lock"),
            oxide_ui::icons::file_lock()
        );
        // A license whatever its extension's language.
        assert_eq!(
            &icon_for_name(&icons, "LICENSE.rst"),
            oxide_ui::icons::file_license()
        );
        assert_eq!(icon_for_name(&icons, "guide.rst"), rst);
        assert_eq!(
            &icon_for_name(&icons, "LICENSE"),
            oxide_ui::icons::file_license()
        );
    }

    /// A language's Code Style page (S23): three settings on its page,
    /// its files found by extension; registered once.
    #[test]
    fn languages_get_code_style_pages() {
        let g = GrammarContribution {
            names: vec!["zedlang"],
            extensions: vec!["zed", "zedx"],
            make: std::sync::Arc::new(|| Err("none".into())),
        };
        let defs = code_style_settings("zedlang", "Zedlang", std::slice::from_ref(&g));
        let keys: Vec<&str> = defs.iter().map(|d| d.key).collect();
        assert_eq!(
            keys,
            [
                "code_style.zedlang.indent",
                "code_style.zedlang.indent_size",
                "code_style.zedlang.hard_wrap"
            ]
        );
        assert!(defs.iter().all(|d| d.page == "Editor/Code Style/Zedlang"));
        assert_eq!(
            code_style_of(Path::new("/p/a.zedx")),
            Some("code_style.zedlang")
        );
        assert_eq!(code_style_of(Path::new("/p/a.unknown")), None);
        assert!(
            code_style_settings("zedlang", "Zedlang", &[g]).is_empty(),
            "once"
        );
    }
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
            init_for: None,
            install_hint: None,
            init_options: None,
            on_start: None,
            runtime_download: None,
            watch_files: crate::language::FileWatch::Own,
            download: None,
            env: Vec::new(),
            reports_status: false,
            settings: json!({ "a": 1, "check": { "on": false, "keep": true } }),
            root_for: |_| None,
            semantic_capture: standard_semantic_capture,
            consent: None,
            companion: None,
            settings_for: None,
            icon: None,
            completion_detail: None,
            library_symbols: None,
            wanted: None,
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
