//! Language servers for open documents (D-076), generic over whatever
//! servers Language Profiles contribute. One server per (server, workspace
//! root), started when its first document opens. Everything here runs on
//! the UI thread but never waits: `oxide-lsp` queues messages and delivers
//! results as events, with the host's `Waker` nudging the UI thread.
//!
//! - **Reconciled each frame** against the editor area: new documents are
//!   opened on their server, closed ones get `didClose`.
//! - **Sync:** a new buffer version sends its recorded changes as one
//!   incremental `didChange`, then pulls diagnostics.
//! - **Diagnostics** apply only to the document version they're for.
//! - **Semantic tokens** (D-078), once the server is ready: for each
//!   document on open, after each change and when the server asks for a
//!   refresh. They're used only for the version on screen, and handed to
//!   the syntax layer as captured byte ranges.
//! - **Completion** for the active editor after identifier characters, `.`
//!   or `::`; a newer request cancels the older one, and an answer is used
//!   only if caret and version still match.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use oxide_editor::{EditorDiagnostic, EditorView};
use oxide_lsp::{
    CodeAction, Goto, Location, LspClient, LspEvent, RequestId, SemanticLegend, Severity,
    WorkspaceSymbol, path_to_uri,
};
use oxide_ui::Waker;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::completion::Completion;
use crate::language::{FileWatch, LanguageServer};

/// Changes on disk for a server that registered watchers (D-1122).
type FileJob = (Vec<oxide_lsp::FileNotifier>, crate::watch::Changes);
use crate::profile::TaskProgress;
use crate::syntax_theme::{Highlight, capture_style};

/// A server that stops by itself is started again at most this many
/// times in this long (S25).
const MAX_CRASHES: usize = 3;
const CRASH_WINDOW: Duration = Duration::from_secs(180);

/// How long a server may take to answer `initialize` (S25; 0: no limit),
/// from the settings.
static START_TIMEOUT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(120);

/// The setting.
pub const START_TIMEOUT_KEY: &str = "language_servers.start_timeout";

pub fn settings() -> Vec<crate::settings::SettingDef> {
    vec![crate::settings::SettingDef::int(
        START_TIMEOUT_KEY,
        "Wait for a language server to start (seconds)",
        "Languages & Frameworks/Language Servers",
        120,
        0,
        3600,
    )
    .help("A server that hasn't answered by then is stopped and marked failed (0: wait as long as it takes). A server that stops by itself while working is started again, up to three times in three minutes.")]
}

pub fn set_start_timeout(secs: u64) {
    START_TIMEOUT.store(secs, std::sync::atomic::Ordering::Relaxed);
}

/// Whether a server that stopped by itself at `now` is started again: not
/// if it already has been `MAX_CRASHES` times in `CRASH_WINDOW`. Noted.
fn restart_after_crash(crashes: &mut Vec<Instant>, now: Instant) -> bool {
    crashes.retain(|t| now.duration_since(*t) < CRASH_WINDOW);
    if crashes.len() >= MAX_CRASHES {
        return false;
    }
    crashes.push(now);
    true
}

/// The notice for server `name` that keeps stopping: its own advice when
/// it has some (a companion's, D-1070), else how to restart it.
fn keeps_stopping(name: &str, advice: Option<&str>) -> String {
    match advice {
        Some(a) => format!("{name} keeps stopping. {a}"),
        None => format!(
            "{name} keeps stopping: restart it from the status bar's language services when it can run"
        ),
    }
}

/// The last thing a server said before it stopped (D-1120), for a
/// notice: `: thread 'main' panicked…`, or nothing.
fn last_words(log: &oxide_lsp::ServerLog) -> String {
    match log.last_error() {
        Some(e) => {
            let e = e.trim();
            let cut: String = e.chars().take(160).collect();
            let more = if cut.len() < e.len() { "…" } else { "" };
            format!(": {cut}{more}")
        }
        None => String::new(),
    }
}

fn start_timeout() -> Option<Duration> {
    let s = START_TIMEOUT.load(std::sync::atomic::Ordering::Relaxed);
    (s > 0).then(|| Duration::from_secs(s))
}

struct Server {
    root: PathBuf,
    spec: usize,
    client: Option<LspClient>,
    name: String,
    /// Its state before it's working: starting, not found, exited.
    progress: Option<String>,
    /// Work-done progress under way, by token (D-118).
    work: Vec<(String, TaskProgress)>,
    /// When the work under way began, by token, and whether any of it
    /// was long (an import, indexing: D-499).
    work_started: HashMap<String, Instant>,
    long_work: bool,
    quiescent: bool,
    started: Instant,
    /// When it stopped by itself lately (S25): restarted up to
    /// `MAX_CRASHES` times in `CRASH_WINDOW`.
    crashes: Vec<Instant>,
    ready_after: Option<f32>,
    /// What it said and what became of it, kept across restarts (D-1120).
    log: oxide_lsp::ServerLog,
    /// Stopped from Language Services: not started again until asked.
    stopped: bool,
    legend: Option<SemanticLegend>,
    /// Styles by (token type, modifier bits), as the profile maps them.
    /// Each (type, modifiers)'s look, and whether it's a local or a
    /// parameter (semantic highlighting's colours, S21).
    captures: HashMap<(u32, u32), Option<(Highlight, bool)>>,
}

impl Server {
    /// Whether to ask for semantic tokens: the server offers them and has
    /// loaded the workspace (earlier, every name would be unresolved).
    fn wants_tokens(&self) -> bool {
        self.client.is_some() && self.legend.is_some() && self.ready_after.is_some()
    }
}

/// `path` if it's a file, else every file under it (D-248).
fn files_under(path: &Path) -> Vec<PathBuf> {
    if !path.is_dir() {
        return vec![path.to_path_buf()];
    }
    let mut out = Vec::new();
    let mut stack = vec![path.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out
}

/// Formatter markers (S19, IntelliJ's "Turn formatter on/off with markers
/// in code comments"): off by default.
static FORMATTER_MARKERS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_formatter_markers(on: bool) {
    FORMATTER_MARKERS.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// A formatter's edits less those touching lines between `@formatter:off`
/// and `@formatter:on` (or the end), when the markers are on.
pub fn keep_formatter_off(
    lines: &[String],
    edits: Vec<(oxide_lsp::Range, String)>,
) -> Vec<(oxide_lsp::Range, String)> {
    if !FORMATTER_MARKERS.load(std::sync::atomic::Ordering::Relaxed) {
        return edits;
    }
    let mut off: Vec<(u32, u32)> = Vec::new();
    let mut start: Option<u32> = None;
    for (i, l) in lines.iter().enumerate() {
        let i = i as u32;
        if start.is_none() && l.contains("@formatter:off") {
            start = Some(i);
        } else if let Some(s) = start
            && l.contains("@formatter:on")
        {
            off.push((s, i));
            start = None;
        }
    }
    if let Some(s) = start {
        off.push((s, u32::MAX));
    }
    if off.is_empty() {
        return edits;
    }
    edits
        .into_iter()
        .filter(|(r, _)| {
            !off.iter()
                .any(|&(a, b)| r.start.line <= b && r.end.line >= a)
        })
        .collect()
}

/// Completion's Match case (S19, IntelliJ's Code Completion setting):
/// 0 none, 1 the first letter (IntelliJ's default), 2 all letters.
static COMPLETION_CASE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

/// Set completion's Match case from its setting's value (`none`,
/// `first`, `all`).
pub fn set_completion_case(mode: &str) {
    let m = match mode {
        "none" => 0,
        "all" => 2,
        _ => 1,
    };
    COMPLETION_CASE.store(m, std::sync::atomic::Ordering::Relaxed);
}

/// Whether `candidate` matches what was `typed` in case as the setting
/// asks: its first letter as typed, or every typed letter in order.
fn case_matches(candidate: &str, typed: &str) -> bool {
    match COMPLETION_CASE.load(std::sync::atomic::Ordering::Relaxed) {
        0 => true,
        // The first letter typed appears in the candidate as typed
        // (`st` doesn't offer `String`; `from` still offers `try_from`).
        1 => typed
            .chars()
            .next()
            .is_none_or(|t| !t.is_alphabetic() || candidate.contains(t)),
        _ => {
            let mut rest = candidate.chars();
            typed.chars().all(|t| rest.any(|c| c == t))
        }
    }
}

/// Lookup rows from a server's items for `prefix` (typed over `typed`,
/// chars): matched fuzzily, prefix matches first, then the server's own
/// order; at most 200. Returns them and the row to select (the server's
/// preselected item, else the first).
fn completion_entries(
    buffer: &oxide_text::Buffer,
    items: Vec<oxide_lsp::CompletionItem>,
    prefix: &str,
    typed: Range<usize>,
) -> (Vec<crate::completion::Entry>, usize) {
    use oxide_ui::fuzzy::fuzzy_match;
    let chars = |r: &oxide_lsp::Range| {
        buffer.char_at_utf16(r.start.line, r.start.character)
            ..buffer.char_at_utf16(r.end.line, r.end.character)
    };
    let lower = prefix.to_lowercase();
    // Tiers, best first (IntelliJ's): exactly what was typed, then
    // starting with it, then other fuzzy matches; the server's order
    // within each.
    let mut found: Vec<((bool, bool), oxide_lsp::CompletionItem)> = items
        .into_iter()
        .filter_map(|i| {
            if prefix.is_empty() {
                return Some(((false, true), i));
            }
            fuzzy_match(&i.filter_text, prefix)?;
            if !case_matches(&i.filter_text, prefix) {
                return None;
            }
            let exact = i.filter_text == prefix;
            Some(((exact, i.filter_text.to_lowercase().starts_with(&lower)), i))
        })
        .collect();
    found.sort_by(|(ta, a), (tb, b)| {
        tb.cmp(ta)
            .then(a.sort_text.cmp(&b.sort_text))
            .then(a.label.cmp(&b.label))
    });
    found.truncate(200);
    // An exact match is selected over the server's preselected item.
    let selected = if found.first().is_some_and(|((exact, _), _)| *exact) {
        0
    } else {
        found.iter().position(|(_, i)| i.preselect).unwrap_or(0)
    };
    let entries = found
        .into_iter()
        .map(|(_, i)| crate::completion::Entry {
            matches: if prefix.is_empty() {
                Vec::new()
            } else {
                fuzzy_match(&i.label, prefix).map_or_else(Vec::new, |m| m.ranges)
            },
            label_detail: i.label_detail.clone().unwrap_or_default(),
            detail: i.detail.clone().unwrap_or_default(),
            kind: i.kind,
            documentation: i.documentation.clone(),
            choice: crate::completion::Choice {
                range: i.replace.as_ref().map_or(typed.clone(), chars),
                text: i.insert.clone(),
                snippet: i.snippet,
                others: i
                    .additional
                    .iter()
                    .map(|(r, t)| (chars(r), t.clone()))
                    .collect(),
                resolve: i.resolve.clone(),
                retrigger: i.retrigger,
                files: Vec::new(),
            },
            deprecated: i.deprecated,
            label: i.label,
        })
        .collect();
    (entries, selected)
}

/// A profile's completion answer: editor, version, caret, items.
type SourceDone = (
    WidgetId,
    u64,
    usize,
    Option<Vec<crate::profile::SourceItem>>,
);

impl Analysis {
    /// Ask the profiles' completion for `editor`'s caret, if one serves
    /// its file (D-720), on a worker. Returns whether one was asked.
    fn ask_completion_source(&mut self, tree: &mut WidgetTree, editor: WidgetId) -> bool {
        self.source_asked = None;
        self.held_lookup = None;
        self.source_entries = None;
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let Some(path) = e.path.clone() else {
            return false;
        };
        let Some(source) = self
            .completion_sources
            .iter()
            .find(|s| crate::profile::file_is(&s.names, &s.extensions, &path))
            .cloned()
        else {
            return false;
        };
        self.source_adds = source.adds;
        let (version, caret) = (e.buffer.version(), e.buffer.caret());
        let text = e.buffer.text();
        let byte = e.buffer.rope().char_to_byte(caret);
        let tx = self.source_done.0.clone();
        let waker = self.waker.clone();
        let work = move || {
            let items = (source.complete)(&path, &text, byte);
            let _ = tx.send((editor, version, caret, items));
            if let Some(w) = waker {
                w.wake();
            }
        };
        if self.waker.is_some() {
            std::thread::spawn(work);
        } else {
            work();
        }
        self.source_asked = Some((editor, version, caret, None));
        true
    }

    /// A profile's completion answered: its items shown, else the server's
    /// held lookup.
    fn poll_completion_sources(&mut self, tree: &mut WidgetTree) {
        while let Ok((editor, version, caret, items)) = self.source_done.1.try_recv() {
            let Some((e, v, c, None)) = self.source_asked else {
                continue;
            };
            if (e, v, c) != (editor, version, caret) {
                continue;
            }
            let Some(view) = tree.get_mut_quiet::<EditorView>(editor) else {
                continue;
            };
            if view.buffer.version() != version || view.buffer.caret() != caret {
                continue;
            }
            let items = items.unwrap_or_default();
            if items.is_empty() {
                self.source_asked = Some((e, v, c, Some(false)));
                if let Some((he, start, entries, selected, language)) = self.held_lookup.take()
                    && he == editor
                {
                    self.completion.language = language;
                    self.completion
                        .present(tree, editor, start, entries, selected);
                }
                continue;
            }
            self.source_asked = Some((e, v, c, Some(true)));
            self.held_lookup = None;
            let b = &view.buffer;
            let rope = b.rope().clone();
            let pos = |byte: usize| {
                let (line, character) =
                    b.utf16_position(rope.byte_to_char(byte.min(rope.len_bytes())));
                oxide_lsp::Position { line, character }
            };
            // What each item puts elsewhere (S23), found again by what it
            // shows and inserts once the rows are made.
            let also: Vec<((String, String), Vec<crate::profile::FileInsert>)> = items
                .iter()
                .filter(|i| !i.also.is_empty())
                .map(|i| ((i.label.clone(), i.insert.clone()), i.also.clone()))
                .collect();
            let start_byte = items.iter().map(|i| i.replace.start).min().unwrap_or(0);
            let start = rope
                .byte_to_char(start_byte.min(rope.len_bytes()))
                .min(caret);
            let lsp: Vec<oxide_lsp::CompletionItem> = items
                .into_iter()
                .map(|i| oxide_lsp::CompletionItem {
                    filter_text: i.label.clone(),
                    sort_text: i.sort.clone(),
                    detail: (!i.detail.is_empty()).then(|| i.detail.clone()),
                    kind: i.kind,
                    insert: i.insert.clone(),
                    replace: Some(oxide_lsp::Range {
                        start: pos(i.replace.start),
                        end: pos(i.replace.end),
                    }),
                    snippet: i.snippet,
                    additional: i
                        .additional
                        .iter()
                        .map(|(r, t)| {
                            (
                                oxide_lsp::Range {
                                    start: pos(r.start),
                                    end: pos(r.end),
                                },
                                t.clone(),
                            )
                        })
                        .collect(),
                    documentation: i.documentation.clone(),
                    label_detail: None,
                    preselect: i.preselect,
                    resolve: None,
                    retrigger: false,
                    deprecated: false,
                    label: i.label,
                })
                .collect();
            let prefix: String = rope.slice(start..caret).to_string();
            let (mut entries, selected) = completion_entries(b, lsp, &prefix, start..caret);
            for e in &mut entries {
                if let Some((_, files)) = also
                    .iter()
                    .find(|((l, t), _)| *l == e.label && *t == e.choice.text)
                {
                    e.choice.files = files.clone();
                }
            }
            // Joining the server's (S23): after its rows, now if they're
            // here, else when they come.
            if self.source_adds {
                if let Some((he, hs, mut held, hsel, language)) = self.held_lookup.take()
                    && he == editor
                    && hs == start
                {
                    held.extend(entries);
                    self.completion.language = language;
                    self.completion.present(tree, editor, start, held, hsel);
                    continue;
                }
                self.source_entries = Some((editor, version, caret, start, entries.clone()));
            }
            self.completion.language = String::new();
            self.completion
                .present(tree, editor, start, entries, selected);
        }
    }
}

/// A semantic token's look: its capture's style, always with a colour (a
/// token is the server's word on what the text is, so it replaces the
/// grammar's colour), struck through if deprecated (LSP's standard
/// modifier).
fn semantic_style(capture: &str, modifiers: &[&str]) -> Option<Highlight> {
    let mut h = capture_style(capture).unwrap_or_default();
    h.color = Some(h.color.unwrap_or(oxide_ui::theme::TEXT.get()));
    h.strikethrough |= modifiers.contains(&"deprecated");
    Some(h)
}

/// Of a file's code actions, the one that optimizes its imports (D-593):
/// titled `title`, else of kind `source.organizeImports`; not one the
/// server disabled.
pub fn imports_action(actions: Vec<CodeAction>, title: Option<&str>) -> Option<CodeAction> {
    actions.into_iter().find(|a| {
        a.disabled.is_none()
            && match title {
                Some(t) => a.title == t,
                None => a
                    .kind
                    .as_deref()
                    .is_some_and(|k| k.starts_with("source.organizeImports")),
            }
    })
}

/// Whether to ask for completion (D-590), from what the user did
/// (`Completion::changed`: nothing, typed, or only moved): ⌃Space always;
/// typing when suggestions show as you type, or a lookup is open to
/// narrow. `None`: nothing to do; `Some(false)`: moved (the lookup goes).
fn wants_completion(changed: Option<bool>, explicit: bool, auto: bool, open: bool) -> Option<bool> {
    match changed {
        Some(typed) => Some((typed && (auto || open)) || explicit),
        None if explicit => Some(true),
        None => None,
    }
}

/// What a request at the caret is for (D-595).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// A language's own request (its index among the contributions).
    Contributed(usize),
    /// Type Info (⌃⇧P): the hover's first code block.
    TypeInfo,
    /// Quick Definition (⌥Space): the definition's code.
    QuickDefinition,
    /// Call Hierarchy (⌃⌥H, D-596): the items at the caret.
    CallHierarchy,
}

/// A server's text edits (LSP ranges and their new text).
pub type TextEdits = Vec<(oxide_lsp::Range, String)>;

/// A document highlight answer (D-586): the editor, the version and caret
/// it's for, and the uses (chars, and whether each writes).
pub type HighlightResult = (WidgetId, u64, usize, Vec<(Range<usize>, bool)>);

/// A hover answer: editor, the char asked about, Markdown, and the range
/// it's about (chars).
pub type HoverResult = (WidgetId, usize, Option<String>, Option<Range<usize>>);

/// Fresh semantic tokens for an editor, as styled byte ranges per row.
/// Editor ▸ General ▸ Code Folding ▸ Fold by default (S21): what a file
/// opens with folded, by the language server's kinds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FoldDefaults {
    pub imports: bool,
    pub header: bool,
    pub comments: bool,
    pub regions: bool,
}

impl FoldDefaults {
    /// Whether a range of `kind` folds (`first`: it starts the file).
    pub fn folds(&self, kind: &str, first: bool) -> bool {
        match kind {
            "imports" => self.imports,
            "comment" if first => self.header,
            "comment" => self.comments,
            "region" => self.regions,
            _ => false,
        }
    }
}

pub struct SemanticUpdate {
    pub editor: WidgetId,
    pub rows: Vec<Vec<(Range<usize>, Highlight)>>,
    pub ms: f32,
}

/// What writes an inlay hint into the code (D-533).
pub type HintEdits = Vec<(oxide_lsp::Range, String)>;

struct Doc {
    server: usize,
    uri: String,
    /// Its LSP `languageId` (a server may take several; D-330).
    language: &'static str,
    sent_version: u64,
    doc_version: i64,
    pull: Option<RequestId>,
    /// A pull of its diagnostics has been answered (D-652: Analyze code
    /// waits for one).
    answered: bool,
    /// The semantic tokens request in flight, and when it was sent.
    tokens: Option<(RequestId, Instant)>,
    /// Every problem shown, in current positions (context for code
    /// actions, the Problems view): `pulled` plus `checked`.
    diagnostics: Vec<oxide_lsp::Diagnostic>,
    /// The server's own problems, pulled for `doc_version`.
    pulled: Vec<oxide_lsp::Diagnostic>,
    /// Pushed after a save (rust-analyzer's `cargo clippy`, D-125), each
    /// held by a buffer marker so it follows edits made since.
    checked: Vec<(usize, oxide_lsp::Diagnostic)>,
    /// The hash of the text last saved (or loaded) that we told the
    /// server about.
    saved: Option<u64>,
    /// An inlay hints request in flight (D-101).
    hints: Option<RequestId>,
    /// The hints shown: for which document version and lines.
    hints_for: Option<(i64, (u32, u32))>,
    /// The hints shown that can be written into the code (D-533): their
    /// line, label and edits.
    hint_edits: Vec<(u32, String, HintEdits)>,
    /// A folding ranges request in flight, and the version the editor has
    /// them for (D-214).
    folds: Option<RequestId>,
    folds_for: Option<i64>,
    /// The document as companion servers have it (D-519): each its own
    /// versions and problems.
    companions: Vec<Doc>,
    /// Whether companions were looked for (after it opened, or one of
    /// them restarted).
    companions_found: bool,
}

/// A code actions request to a document's servers (D-519): each server's
/// request, and the answers so far by server; for the editor, buffer
/// version and caret asked about.
struct ActionsAsk {
    asks: Vec<(usize, RequestId)>,
    got: Vec<(usize, Vec<CodeAction>)>,
    editor: WidgetId,
    version: u64,
    caret: usize,
}

impl ActionsAsk {
    /// Take server `s`'s answer to `id`; true if it was one of these.
    fn answer(&mut self, s: usize, id: RequestId, actions: Vec<CodeAction>) -> bool {
        let Some(i) = self.asks.iter().position(|&a| a == (s, id)) else {
            return false;
        };
        self.asks.remove(i);
        self.got.push((s, actions));
        true
    }

    fn is(&self, s: usize, id: RequestId) -> bool {
        self.asks.contains(&(s, id))
    }

    /// Every answer, the main server's first, each title once.
    fn merged(&mut self, order: &[usize]) -> Vec<CodeAction> {
        let rank = |s: usize| order.iter().position(|&o| o == s).unwrap_or(usize::MAX);
        self.got.sort_by_key(|(s, _)| rank(*s));
        let mut out: Vec<CodeAction> = Vec::new();
        for (s, actions) in self.got.drain(..) {
            for mut a in actions {
                if out.iter().any(|o| o.title == a.title) {
                    continue;
                }
                a.server = s;
                out.push(a);
            }
        }
        out
    }
}

impl Doc {
    fn request_tokens(&mut self, server: &Server) {
        let Some(c) = server
            .client
            .as_ref()
            .filter(|c| server.wants_tokens() && c.supports("semanticTokensProvider"))
        else {
            return;
        };
        if let Some((t, _)) = self.tokens.take() {
            c.cancel(t);
        }
        self.tokens = Some((
            c.semantic_tokens(&self.uri, self.doc_version),
            Instant::now(),
        ));
    }
}

/// A server's command with the project's environment under its own
/// (D-751).
fn with_env(
    env: &[(String, String)],
    mut cmd: oxide_lsp::ServerCommand,
) -> oxide_lsp::ServerCommand {
    let mut all = env.to_vec();
    all.append(&mut cmd.env);
    cmd.env = all;
    cmd
}

/// A server's name until it says its own: its program's file name, not
/// a toolchain's full path (D-331).
/// A size as the download question says it: `662 MB`, `1.2 GB`.
pub fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1_000_000.0;
    if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1000.0)
    } else {
        format!("{} MB", mb.round() as u64)
    }
}

fn program_name(command: &str) -> String {
    std::path::Path::new(command)
        .file_name()
        .map_or_else(|| command.to_string(), |n| n.to_string_lossy().into_owned())
}

/// The char at an LSP position (line, UTF-16 column) in `text`, clamped.
pub(crate) fn char_at_utf16(text: &ropey::Rope, at: oxide_lsp::Position) -> usize {
    let line = (at.line as usize).min(text.len_lines().saturating_sub(1));
    let start = text.line_to_char(line);
    let mut units = 0;
    for (i, c) in text.line(line).chars().enumerate() {
        if units >= at.character as usize || c == '\n' {
            return start + i;
        }
        units += c.len_utf16();
    }
    start + text.line(line).len_chars()
}

/// Where a diagnostic's wavy underline goes: its line, and the byte
/// range in that line from its start to its end (or the line's end, if it
/// ends on another line), at least one character.
/// Problems through the inspection profile (D-710): those whose
/// inspection is off or suppressed dropped, the others at their profile's
/// severity; and the editor's underlines for those shown.
pub fn resolve(
    resolver: &crate::inspections::Resolver,
    path: &std::path::Path,
    rope: &ropey::Rope,
    all: Vec<oxide_lsp::Diagnostic>,
    later: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
) -> (Vec<oxide_lsp::Diagnostic>, Vec<EditorDiagnostic>) {
    // Suppression comments are looked for only when the file has one,
    // and the language's scopes for them all found with one parse
    // (D-715), not one a problem.
    let suppressor = rope
        .chunks()
        .any(|c| c.contains("noinspection"))
        .then(|| {
            let ids: std::collections::HashSet<String> =
                all.iter().filter_map(|d| resolver.id_of(path, d)).collect();
            resolver.suppressor_cached(path, rope, |id| ids.contains(id), later)
        })
        .filter(|s| !s.is_empty());
    let mut kept = Vec::with_capacity(all.len());
    let mut converted = Vec::new();
    for mut d in all {
        let Some(level) = resolver.level(path, &d) else {
            continue;
        };
        if let Some(s) = &suppressor
            && let Some(id) = resolver.id_of(path, &d)
            && s.suppressed(d.range.start.line as usize, &id)
        {
            continue;
        }
        // Hints stay hints (fixes at the caret, not shown) unless the
        // profile shows them.
        let shown = level.shown()
            && !(d.severity == Severity::Hint && level == crate::inspections::Level::Information);
        d.severity = level.lsp();
        if shown {
            let (line, start, end) = underline(rope, &d.range);
            converted.push(EditorDiagnostic {
                runtime: false,
                look: resolver.look(&level),
                line,
                start,
                end,
                message: d.message.clone(),
                error: d.severity == Severity::Error,
            });
        }
        kept.push(d);
    }
    (kept, converted)
}

/// Fix All's requests (D-710): (server, request, problem) still out;
/// then the chosen fixes' edits being resolved (D-719: a server that
/// resolves lazily may send a quick fix without its edit).
struct FixAllAsk {
    editor: WidgetId,
    version: u64,
    asks: Vec<(usize, RequestId, usize)>,
    got: Vec<Vec<CodeAction>>,
    resolving: Vec<(usize, RequestId, usize)>,
}

fn underline(rope: &ropey::Rope, range: &oxide_lsp::Range) -> (usize, usize, usize) {
    let line = (range.start.line as usize).min(rope.len_lines().saturating_sub(1));
    let text = rope.line(line);
    // The byte of a UTF-16 column, clamped to the line before its ending.
    let byte_at = |col: u32| {
        let (mut units, mut byte) = (0, 0);
        for c in text.chars() {
            if units >= col || c == '\n' || c == '\r' {
                break;
            }
            units += c.len_utf16() as u32;
            byte += c.len_utf8();
        }
        byte
    };
    let start = byte_at(range.start.character);
    let mut end = if range.end.line == range.start.line {
        byte_at(range.end.character)
    } else {
        byte_at(u32::MAX)
    };
    if end <= start {
        let next = text.byte_slice(start..).chars().next();
        end = start + next.map_or(1, char::len_utf8);
    }
    (line, start, end)
}

/// How often a check's streamed diagnostics are shown: each set takes a
/// few ms for thousands of problems, and rust-analyzer sends a new one
/// after every message.
const PUSHED_EVERY: Duration = Duration::from_millis(250);

/// `events` without diagnostics a later one in it replaces: a server
/// publishes a file's whole set each time, and rust-analyzer republishes
/// a check's growing set after every message (thousands, for a big file
/// with many problems), so handling each one is quadratic (D-203).
fn latest_diagnostics(events: Vec<LspEvent>) -> Vec<LspEvent> {
    let mut seen = std::collections::HashSet::new();
    let mut kept: Vec<LspEvent> = events
        .into_iter()
        .rev()
        .filter(|e| match e {
            LspEvent::Diagnostics { uri, pulled, .. } => seen.insert((uri.clone(), *pulled)),
            _ => true,
        })
        .collect();
    kept.reverse();
    kept
}

/// How a language server is doing, for the Language Services popup
/// (D-123).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServerState {
    Starting,
    Working,
    Ready,
    /// Not found, or exited.
    Failed,
    /// Stopped from Language Services (D-1120).
    Stopped,
}

/// A language server as the Language Services popup shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct ServerInfo {
    /// What it calls itself (with its version, once initialized).
    pub name: String,
    pub root: PathBuf,
    pub state: ServerState,
    pub detail: String,
    /// Its program, as the language names it.
    pub command: String,
    /// The language it serves (its LSP id) and the extensions it takes:
    /// its icon, and its settings page.
    pub language: &'static str,
    pub extensions: Vec<&'static str>,
    /// Its own icon, an SVG (`LanguageServer::icon`, D-1125).
    pub icon: Option<&'static [u8]>,
    /// Something wrong (D-1120): it failed, or stopped by itself lately.
    /// The popup's problem button, which opens its log.
    pub problem: Option<String>,
    pub log: oxide_lsp::ServerLog,
}

/// Work-done progress at least this long is an import or indexing, after
/// which what a server knows of the project may have changed (D-499).
const LONG_WORK: Duration = Duration::from_secs(1);

/// A pending completion: server, request, editor, prefix start, caret and
/// buffer version it was asked for.
type PendingCompletion = (usize, RequestId, WidgetId, usize, usize, u64);

pub struct Analysis {
    /// Inspection profiles' say over problems (D-710): which show, at
    /// what severity, and which are suppressed.
    pub resolver: std::rc::Rc<crate::inspections::Resolver>,
    specs: Vec<LanguageServer>,
    /// Matches and sends file changes to servers that registered watchers,
    /// in order (D-1122); started with the first.
    file_jobs: std::sync::OnceLock<std::sync::mpsc::Sender<FileJob>>,
    /// Each server's watchers' generation when their folders were last
    /// shared with the project's watcher (`None`: not running).
    watched_generations: Vec<Option<u64>>,
    /// Safe Mode (D-750): no server starts until the project is trusted
    /// (they run its build scripts and macros, or tools it names).
    on_hold: bool,
    /// The project's environment variables (D-751), set for every server
    /// under its own.
    env: Vec<(String, String)>,
    /// Pushed diagnostics waiting to be shown (`PUSHED_EVERY`): server
    /// and event; when some were last shown; a wake-up is coming.
    held: Vec<(usize, LspEvent)>,
    pushed_at: Option<Instant>,
    held_timer: bool,
    waker: Option<Waker>,
    /// Files whose suppressions a worker found (D-715).
    resuppressed: std::sync::Arc<std::sync::Mutex<Vec<PathBuf>>>,
    /// Ask for inlay hints (the editor's setting, D-160).
    pub inlay_hints: bool,
    /// Typing opens completion (D-590); off, only ⌃Space does (and typing
    /// refines a lookup already open).
    pub auto_completion: bool,
    /// Power Save Mode (S21): no diagnostics asked of servers after edits
    /// (what they push still shows).
    pub power_save: bool,
    /// What folds when a file opens (S21).
    pub fold_defaults: FoldDefaults,
    /// Semantic highlighting (S21): each local's and parameter's own
    /// colour, from its name.
    pub rainbow: bool,
    /// Profiles' completion in their files (D-720), what they answered
    /// (editor, version, caret, items), the request asked of them and
    /// whether it took over (`None`: not answered yet), and the server's
    /// lookup held meanwhile (editor, start, rows, selected, language).
    pub completion_sources: Vec<crate::profile::CompletionSource>,
    source_done: (
        std::sync::mpsc::Sender<SourceDone>,
        std::sync::mpsc::Receiver<SourceDone>,
    ),
    source_asked: Option<(WidgetId, u64, usize, Option<bool>)>,
    /// Lookup rows being resolved for their type and documentation
    /// (D-1123): (server, request) → (the lookup's generation, item).
    describing: HashMap<(usize, RequestId), (u64, usize)>,
    #[allow(clippy::type_complexity)]
    held_lookup: Option<(
        WidgetId,
        usize,
        Vec<crate::completion::Entry>,
        usize,
        String,
    )>,
    /// The profile's source asked adds to the server's items (S23), and
    /// what it gave, while the server's are still to come (editor,
    /// version, caret, start, rows).
    source_adds: bool,
    /// Documents saved so far (S23: Problems' profile tabs check again).
    pub saves: u64,
    source_entries: Option<(WidgetId, u64, usize, usize, Vec<crate::completion::Entry>)>,
    /// Files outside it are served by an existing server (D-082).
    pub project_root: Option<PathBuf>,
    /// The in-process servers have been started for the project (D-671).
    in_process_started: bool,
    /// Why servers couldn't start (`LanguageServer::init_for`, D-408),
    /// for the workbench to notify once each.
    pub notices: Vec<String>,
    /// Notices about a server (D-1120): shown with a link to its log.
    pub server_notices: Vec<(usize, String)>,
    servers: Vec<Server>,
    docs: HashMap<WidgetId, Doc>,
    pending: Option<PendingCompletion>,
    pub completion: Completion,
    /// Last diagnostics/completion latency, for the status bar.
    pub completion_ms: Option<f32>,
    /// ⌃Space: complete at the caret on the next sync, typed or not.
    pub complete_now: bool,
    /// A resolve in flight: server, id, and the accepted item's
    /// (editor, version after accepting, where it went in).
    resolving: Option<(usize, RequestId, WidgetId, u64, usize)>,
    /// Semantic tokens ready for the syntax layer.
    pub semantic: Vec<SemanticUpdate>,
    /// Code marked unused, inactive or deprecated (D-598), for the syntax
    /// layer: each document's rows.
    pub marks: Vec<(WidgetId, crate::semantic::Rows)>,
    /// Names the server can't resolve (D-601), from tokens its language
    /// maps to `error.unresolved`: (editor, buffer version, ranges).
    pub unresolved: Vec<(WidgetId, u64, Vec<oxide_lsp::Range>)>,
    /// `workspace/symbol` requests in flight: (server, id).
    symbol_requests: Vec<(usize, RequestId)>,
    /// Their answers, for Search Everywhere: (server, id, symbols).
    pub symbol_results: Vec<(usize, RequestId, Vec<WorkspaceSymbol>)>,
    /// A go-to request in flight: server, id, editor, and the buffer
    /// version and caret it was asked for.
    goto_pending: Option<(usize, RequestId, WidgetId, u64, usize)>,
    /// What it looks for.
    goto_kind: Goto,
    /// Its answer, if still for the text and caret on screen.
    pub goto_result: Option<(WidgetId, Goto, Vec<Location>)>,
    /// A ⌘-hover link check in flight: server, id, editor, version, char.
    probe_pending: Option<(usize, RequestId, WidgetId, u64, usize)>,
    /// Its answer: (editor, char) resolves.
    pub probe_result: Option<(WidgetId, usize)>,
    /// A signature help request in flight: server, id, editor, version,
    /// caret.
    signature_pending: Option<(usize, RequestId, WidgetId, u64, usize)>,
    /// Its answer, for the text and caret on screen.
    pub signature_result: Option<(WidgetId, Vec<oxide_lsp::Signature>)>,
    /// Definition lookups in flight: (server, id, tag).
    lookups_pending: Vec<(usize, RequestId, u64)>,
    next_tag: u64,
    /// Their answers: (tag, locations).
    pub lookup_results: Vec<(u64, Vec<Location>)>,
    /// Background go-to requests (the gutter's hierarchy markers, D-482):
    /// (server, id, tag); their answers (an empty list if it failed).
    asks_pending: Vec<(usize, RequestId, u64)>,
    pub ask_results: Vec<(u64, Vec<Location>)>,
    /// Bumped when what servers know of the project may have changed: one
    /// finished loading, or a file was saved (D-482).
    pub project_generation: u64,
    /// Usages counted for hints over declarations (D-481): (server, id,
    /// tag) in flight, and their answers, (tag, the count or `None` when
    /// the server failed, so it's unknown rather than none).
    usages_pending: Vec<(usize, RequestId, u64)>,
    pub usage_results: Vec<(u64, Option<usize>)>,
    /// A hover request in flight: server, id, editor, version, char.
    hover_pending: Option<(usize, RequestId, WidgetId, u64, usize)>,
    /// A document highlight request in flight (D-586): server, id,
    /// editor, version, caret.
    highlight_pending: Option<(usize, RequestId, WidgetId, u64, usize)>,
    pub highlight_result: Option<HighlightResult>,
    /// Its answer, for the text on screen: (editor, char, Markdown, the
    /// range it's about in chars).
    pub hover_result: Option<HoverResult>,
    /// A code actions request in flight, to the document's servers.
    actions_pending: Option<ActionsAsk>,
    /// The intention bulb's own code actions request (D-508); and its
    /// answer, for the text and caret on screen.
    bulb_pending: Option<ActionsAsk>,
    pub bulb_result: Option<(WidgetId, u64, usize, Vec<CodeAction>)>,
    /// Its answer, for the text and caret on screen.
    pub actions_result: Option<(WidgetId, Vec<CodeAction>)>,
    /// Fix All (D-710): the quick fixes asked for each problem, and what
    /// came back (per problem, for the version asked).
    fix_all_pending: Option<FixAllAsk>,
    pub fix_all_result: Option<(WidgetId, u64, Vec<Vec<CodeAction>>)>,
    /// A code action being resolved: server, id, editor, version.
    action_resolving: Option<(usize, RequestId, WidgetId, u64)>,
    /// The resolved action, if nothing changed meanwhile.
    pub action_resolved: Option<CodeAction>,
    /// A code action resolved for ⌥Enter's preview (D-506): server, id,
    /// the row's tag; and the answer, by tag.
    preview_resolving: Option<(usize, RequestId, u64)>,
    pub preview_resolved: Option<(u64, CodeAction)>,
    /// A prepareRename in flight: server, id, editor, version, caret.
    rename_pending: Option<(usize, RequestId, WidgetId, u64, usize)>,
    /// What can be renamed there, for the text on screen.
    pub rename_target: Option<RenameTarget>,
    /// A rename in flight: server, id, editor, version.
    renaming: Option<(usize, RequestId, WidgetId, u64)>,
    /// Its edits, if nothing changed meanwhile.
    pub rename_edit: Option<oxide_lsp::WorkspaceEdit>,
    /// Answers to [`Self::will_rename`] (D-248): server, request, the
    /// edits to make before the files move (`None`: none, or it failed).
    pub will_rename_results: Vec<(usize, RequestId, Option<oxide_lsp::WorkspaceEdit>)>,
    /// Requests from [`Self::will_rename`] still unanswered.
    will_rename_pending: Vec<(usize, RequestId)>,
    /// Why a rename couldn't start or finish (the server's words).
    pub rename_error: Option<String>,
    /// A reformat in flight (D-124): server, id, editor, version, and
    /// whether it asked for a range only.
    formatting: Option<(usize, RequestId, WidgetId, u64, bool)>,
    /// Formatting asked for by saving (D-593): server, id, editor, version.
    save_formatting: Option<(usize, RequestId, WidgetId, u64)>,
    /// A live template's range reformatted (D-645): server, id, editor,
    /// version.
    template_formatting: Option<(usize, RequestId, WidgetId, u64)>,
    /// Its edits, if the text hasn't changed (none when the server
    /// failed: the template stays as it went in).
    pub template_format_result: Option<(WidgetId, TextEdits)>,
    /// Its answer: the editor and its edits (`None`: no edits to make,
    /// the server failed or the text changed).
    pub save_format_result: Option<(WidgetId, Option<TextEdits>)>,
    /// Optimize Imports' code actions in flight (D-593): server, id,
    /// editor, version, and the action's title (else the standard kind).
    /// Languages' own inlay hints (D-914), shown with the servers'.
    pub inlay_finders: Vec<crate::language::InlaysContribution>,
    imports_pending: Option<(usize, RequestId, WidgetId, u64, Option<&'static str>)>,
    /// A Fix All asked of a companion (D-910), and its answer: the
    /// actions, for that editor and version (none if the text moved on).
    fix_pending: Option<(usize, RequestId, WidgetId, u64)>,
    pub fix_result: Option<(WidgetId, Vec<CodeAction>)>,
    /// Its answer: the editor and the action that optimizes its imports,
    /// if the server offered one.
    pub imports_result: Option<(WidgetId, Option<CodeAction>)>,
    /// A request asked at the caret (D-595): server, id, editor, version,
    /// what for.
    request_pending: Option<(usize, RequestId, WidgetId, u64, Asked)>,
    /// Its answer: the editor, what for, and the result (`None`: failed,
    /// or the text changed).
    pub request_result: Option<(WidgetId, Asked, Option<serde_json::Value>)>,
    /// Requests asked by id, several at once (Call Hierarchy's levels,
    /// D-596): (server, id) until answered.
    asked: Vec<(usize, RequestId)>,
    /// Their answers (`None`: failed, or the server went away).
    pub answers: Vec<(usize, RequestId, Option<serde_json::Value>)>,
    /// Why some failed: the server's words, by (server, id).
    pub answer_errors: Vec<((usize, RequestId), String)>,
    /// Its edits, if the text hasn't changed: (editor, edits).
    pub format_result: Option<(WidgetId, Vec<(oxide_lsp::Range, String)>)>,
    /// Why it couldn't reformat (the server's words).
    pub format_error: Option<String>,
    /// Bumped whenever diagnostics arrive (the Problems view follows it).
    pub diagnostics_generation: u64,
    /// Every file's diagnostics from the server's checks (pushed), open
    /// or not, for the Problems view's Project scope (D-309).
    pub checked: std::collections::BTreeMap<PathBuf, Vec<oxide_lsp::Diagnostic>>,
    /// Other views of a document (splits, D-107) → the view it's
    /// registered under. Set by the workbench each frame.
    pub aliases: HashMap<WidgetId, WidgetId>,
    /// Servers that need the user's consent (a plugin's, D-379): asked
    /// and waiting, by spec; answered this run, by spec (so the file isn't
    /// read each frame).
    consent_pending: Vec<(usize, crate::consent::Ask)>,
    consent_known: HashMap<usize, bool>,
    /// Servers' downloads (D-463), and the answers about them.
    downloads: crate::downloads::Downloads,
    /// Downloads answered about, by server and the download's consent key.
    download_known: HashMap<(usize, String), bool>,
    /// Failed downloads already said (each once).
    download_failed: std::collections::HashSet<usize>,
    /// Problems from sources other than servers, by editor: plugins'
    /// inspections (D-380), a shader preview's compiler (D-555); shown
    /// with the server's, or alone for a file no server has. Each source's
    /// own, and all of them merged.
    local: HashMap<WidgetId, Vec<(&'static str, Vec<oxide_lsp::Diagnostic>)>>,
    inspected: HashMap<WidgetId, Vec<oxide_lsp::Diagnostic>>,
    /// Companion servers (spec, root) that aren't installed: not looked
    /// for again this run (D-519).
    missing_companions: std::collections::HashSet<(usize, PathBuf)>,
    /// On-demand companions (specs) actions have been asked of, which
    /// start like the others from then on (D-1070).
    demanded: std::collections::HashSet<usize>,
    /// Code actions' commands run (D-519): (server, request).
    commands_pending: Vec<(usize, RequestId)>,
    /// Edits servers asked for (`workspace/applyEdit`, after a command),
    /// for the workbench to make.
    pub applied_edits: Vec<oxide_lsp::WorkspaceEdit>,
    /// Why a command failed (the server's words).
    pub command_error: Option<String>,
    /// A server asked for a rename to start here (D-520): the document's
    /// URI and the place (LSP line, UTF-16 column), in the text after the
    /// edits in `applied_edits`.
    pub rename_at: Option<(String, (u32, u32))>,
}

/// Something to rename: editor, its chars, where it is (LSP), and the
/// text to start from.
#[derive(Clone, Debug)]
pub struct RenameTarget {
    pub editor: WidgetId,
    pub range: Range<usize>,
    pub at: (u32, u32),
    pub name: String,
}

impl Analysis {
    /// The theme changed (D-339): semantic styles were worked out in its
    /// colours. Forget them and ask every server for its tokens again.
    pub fn theme_changed(&mut self) {
        for s in &mut self.servers {
            s.captures.clear();
        }
        for doc in self.docs.values_mut() {
            doc.request_tokens(&self.servers[doc.server]);
        }
    }

    pub fn new(specs: Vec<LanguageServer>) -> Self {
        Self {
            on_hold: false,
            env: Vec::new(),
            specs,
            file_jobs: std::sync::OnceLock::new(),
            watched_generations: Vec::new(),
            held: Vec::new(),
            pushed_at: None,
            held_timer: false,
            waker: None,
            resuppressed: Default::default(),
            inlay_hints: true,
            auto_completion: true,
            power_save: false,
            fold_defaults: FoldDefaults::default(),
            rainbow: false,
            completion_sources: Vec::new(),
            source_done: std::sync::mpsc::channel(),
            source_asked: None,
            held_lookup: None,
            describing: HashMap::new(),
            source_adds: false,
            saves: 0,
            source_entries: None,
            project_root: None,
            in_process_started: false,
            notices: Vec::new(),
            server_notices: Vec::new(),
            servers: Vec::new(),
            docs: HashMap::new(),
            pending: None,
            completion: Completion::default(),
            completion_ms: None,
            complete_now: false,
            resolving: None,
            semantic: Vec::new(),
            marks: Vec::new(),
            unresolved: Vec::new(),
            symbol_requests: Vec::new(),
            symbol_results: Vec::new(),
            goto_pending: None,
            goto_kind: Goto::Definition,
            goto_result: None,
            probe_pending: None,
            probe_result: None,
            hover_pending: None,
            save_formatting: None,
            save_format_result: None,
            template_formatting: None,
            template_format_result: None,
            inlay_finders: Vec::new(),
            imports_pending: None,
            fix_pending: None,
            fix_result: None,
            imports_result: None,
            request_pending: None,
            request_result: None,
            asked: Vec::new(),
            answers: Vec::new(),
            answer_errors: Vec::new(),
            highlight_pending: None,
            highlight_result: None,
            hover_result: None,
            signature_pending: None,
            signature_result: None,
            lookups_pending: Vec::new(),
            next_tag: 1,
            lookup_results: Vec::new(),
            asks_pending: Vec::new(),
            ask_results: Vec::new(),
            project_generation: 0,
            usages_pending: Vec::new(),
            usage_results: Vec::new(),
            actions_pending: None,
            bulb_pending: None,
            bulb_result: None,
            actions_result: None,
            fix_all_pending: None,
            fix_all_result: None,
            action_resolving: None,
            action_resolved: None,
            preview_resolving: None,
            preview_resolved: None,
            rename_pending: None,
            rename_target: None,
            renaming: None,
            rename_edit: None,
            will_rename_results: Vec::new(),
            will_rename_pending: Vec::new(),
            rename_error: None,
            formatting: None,
            format_result: None,
            format_error: None,
            diagnostics_generation: 0,
            checked: Default::default(),
            aliases: HashMap::new(),
            consent_pending: Vec::new(),
            consent_known: HashMap::new(),
            downloads: Default::default(),
            download_known: HashMap::new(),
            download_failed: Default::default(),
            local: HashMap::new(),
            inspected: HashMap::new(),
            resolver: Default::default(),
            missing_companions: Default::default(),
            demanded: Default::default(),
            commands_pending: Vec::new(),
            applied_edits: Vec::new(),
            command_error: None,
            rename_at: None,
        }
    }

    /// A server waiting for the user's consent, to ask about (D-379).
    pub fn consent_ask(&self) -> Option<(usize, crate::consent::Ask)> {
        self.consent_pending.first().cloned()
    }

    /// The user answered about `spec`'s server: remembered, and it starts
    /// (or doesn't) on the next frame.
    pub fn consent_answered(&mut self, spec: usize, allowed: bool) {
        if let Some(i) = self.consent_pending.iter().position(|(p, _)| *p == spec) {
            let (_, ask) = self.consent_pending.remove(i);
            let _ = crate::consent::remember(&ask.consent, &ask.command, allowed);
            if ask.download.is_some() {
                self.download_known
                    .insert((spec, ask.consent.key.clone()), allowed);
                return;
            }
        }
        self.consent_known.insert(spec, allowed);
    }

    /// The project's environment variables servers get (D-751).
    pub fn env(&self) -> &Vec<(String, String)> {
        &self.env
    }

    /// Change the project's environment variables (D-751): running
    /// servers start again with them.
    pub fn set_env(&mut self, env: Vec<(String, String)>, waker: Option<&Waker>) {
        self.env = env;
        let Some(w) = waker else { return };
        for i in 0..self.servers.len() {
            if self.servers[i].client.is_some() {
                self.restart(i, w);
            }
        }
    }

    /// Hold every server back (Safe Mode, D-750), or let them start: the
    /// open documents get theirs on the next `sync`.
    pub fn hold(&mut self, on: bool) {
        self.on_hold = on;
        if !on && let Some(w) = &self.waker {
            w.wake();
        }
    }

    /// Start the language server `path` would have (it need not exist),
    /// if it isn't running: for a debugger it hosts (D-466).
    pub fn ensure_server(&mut self, path: &Path, waker: &Waker) {
        let _ = self.server_for(path, waker);
    }

    /// Whether a language server is declared for `path`'s files (it need
    /// not be running).
    pub fn serves(&self, path: &Path) -> bool {
        crate::language::file_ext(path).is_some_and(|ext| {
            self.specs
                .iter()
                .any(|s| s.companion.is_none() && s.extensions.contains(&ext.as_str()))
        })
    }

    fn server_for(&mut self, path: &Path, waker: &Waker) -> Option<usize> {
        if self.on_hold {
            return None;
        }
        let ext = crate::language::file_ext(path)?;
        let ext = ext.as_str();
        let spec = self
            .specs
            .iter()
            .position(|s| s.companion.is_none() && s.extensions.contains(&ext))?;
        self.start(spec, path, waker)
    }

    /// The companion servers for `path` (D-519), started if need be; those
    /// not installed are skipped, and on-demand ones until actions are
    /// asked for (D-1070).
    fn companions_for(&mut self, path: &Path, waker: &Waker) -> Vec<usize> {
        if self.on_hold {
            return Vec::new();
        }
        let Some(ext) = crate::language::file_ext(path) else {
            return Vec::new();
        };
        let specs: Vec<usize> = (0..self.specs.len())
            .filter(|&i| {
                self.specs[i]
                    .companion
                    .is_some_and(|c| !c.on_demand || self.demanded.contains(&i))
                    && self.specs[i].extensions.contains(&ext.as_str())
            })
            .collect();
        specs
            .into_iter()
            .filter_map(|spec| self.start(spec, path, waker))
            .collect()
    }

    /// Spec `spec`'s server for `path`: running, or started.
    fn start(&mut self, spec: usize, path: &Path, waker: &Waker) -> Option<usize> {
        // Outside the project (library sources reached by navigation): the
        // project's server knows them; never start one for a library.
        if let Some(project) = &self.project_root
            && !path.starts_with(project)
        {
            return self.servers.iter().position(|s| s.spec == spec);
        }
        let root = (self.specs[spec].root_for)(path)?;
        if let Some(i) = self
            .servers
            .iter()
            .position(|s| s.spec == spec && s.root == root)
        {
            return Some(i);
        }
        let companion = self.specs[spec].companion.is_some();
        if companion && self.missing_companions.contains(&(spec, root.clone())) {
            return None;
        }
        // Only where the project uses it (D-910: a linter's package or
        // configuration); asked once per folder.
        if let Some(wanted) = self.specs[spec].wanted
            && !wanted(&root)
        {
            if companion {
                self.missing_companions.insert((spec, root));
            }
            return None;
        }
        let s = &self.specs[spec];
        let cmd = with_env(&self.env, crate::language::server_command(s, &root));
        // A plugin's server: only once the user allows it (D-379).
        let mut refused = false;
        let mut missing = false;
        if let Some(c) = &s.consent {
            use crate::consent::{self, Answer};
            let line = consent::command_line(&s.command, &s.args);
            let answer = match self.consent_known.get(&spec) {
                Some(true) => Answer::Allowed,
                Some(false) => Answer::Denied,
                None if self.consent_pending.iter().any(|(p, _)| *p == spec) => {
                    return None;
                }
                None => {
                    let a = consent::answer(c, &line);
                    if a != Answer::Unknown {
                        self.consent_known.insert(spec, a == Answer::Allowed);
                    }
                    a
                }
            };
            match answer {
                Answer::Allowed => {}
                Answer::Denied => refused = true,
                Answer::Unknown => {
                    // Nothing to ask about if it isn't installed.
                    let program = Path::new(&cmd.program);
                    let found = if program.is_absolute() {
                        program.is_file()
                    } else {
                        crate::agents::find_program(&cmd.program).is_some()
                    };
                    if !found {
                        missing = true;
                    } else {
                        let resolved = (cmd.program != s.command).then(|| cmd.program.clone());
                        self.consent_pending.push((
                            spec,
                            consent::Ask {
                                consent: c.clone(),
                                command: line,
                                resolved,
                                download: None,
                            },
                        ));
                        return None;
                    }
                }
            }
        }
        // A server that's a download (D-463), and a runtime it runs on
        // when the machine has none (D-477): each asked about, fetched
        // once, in turn; started on the wake after they're ready.
        let mut needed: Vec<crate::language::ServerDownload> = s.download.iter().cloned().collect();
        if let Some(runtime) = s.runtime_download.and_then(|f| f()) {
            needed.push(runtime);
        }
        for d in needed.iter().filter(|d| !d.ready()) {
            use crate::consent::{self, Answer};
            use crate::downloads::Status;
            let language = {
                let mut n = s.language_id.to_string();
                if let Some(c) = n.get(..1) {
                    let upper = c.to_uppercase();
                    n.replace_range(..1, &upper);
                }
                n
            };
            let file = d.file();
            let url = file.map_or("", |f| f.url).to_string();
            let key = crate::language::Consent {
                who: format!("{language}'s language server"),
                key: format!("download:{}", d.folder),
            };
            let known = (spec, key.key.clone());
            let answer = match self.download_known.get(&known) {
                Some(true) => Answer::Allowed,
                Some(false) => Answer::Denied,
                None if self.consent_pending.iter().any(|(p, _)| *p == spec) => return None,
                None => {
                    let a = consent::answer(&key, &url);
                    if a != Answer::Unknown {
                        self.download_known.insert(known, a == Answer::Allowed);
                    }
                    a
                }
            };
            match answer {
                Answer::Unknown => {
                    let host = url
                        .split("://")
                        .nth(1)
                        .and_then(|r| r.split('/').next())
                        .unwrap_or("")
                        .to_string();
                    self.consent_pending.push((
                        spec,
                        consent::Ask {
                            consent: key,
                            command: url,
                            resolved: None,
                            download: Some(consent::DownloadAsk {
                                what: d.what.to_string(),
                                bytes: file.map_or(0, |f| f.bytes),
                                language,
                                host,
                            }),
                        },
                    ));
                    return None;
                }
                Answer::Denied => {
                    refused = true;
                    break;
                }
                Answer::Allowed => match self.downloads.status(d) {
                    None => {
                        self.downloads.start(d, waker);
                        self.notices.push(format!(
                            "Downloading {} ({}) for {language}'s language server…",
                            d.what,
                            size_text(file.map_or(0, |f| f.bytes))
                        ));
                        return None;
                    }
                    Some(Status::Running(_)) => return None,
                    Some(Status::Done) => {}
                    Some(Status::Failed(e)) => {
                        if self.download_failed.insert(spec) {
                            self.notices
                                .push(format!("{language}'s language server: {e}"));
                        }
                        missing = true;
                        break;
                    }
                },
            }
        }
        let w = waker.clone();
        // Its options there, or why it can't start there (D-408).
        let init = crate::language::init_options_at(s, &root);
        if let Err(why) = &init {
            self.notices
                .push(format!("{}: {why}", program_name(&s.command)));
        }
        let log = oxide_lsp::ServerLog::new();
        let client = match &init {
            Ok(init) if !(refused || missing) => LspClient::spawn_logged(
                &cmd,
                &root,
                crate::language::settings_at(s, &root),
                init.clone(),
                log.clone(),
                move || w.wake(),
            )
            .ok()
            .inspect(|c| crate::language::send_on_start(s, c, &root)),
            _ => None,
        };
        // A companion that isn't there: an optional extra, not a problem.
        if companion && client.is_none() {
            self.missing_companions.insert((spec, root));
            return None;
        }
        // Not installed, and not fetchable: how to install it (D-408).
        if client.is_none()
            && !refused
            && init.is_ok()
            && let Some(hint) = s.install_hint
        {
            self.notices
                .push(format!("{} isn't installed: {hint}", s.command));
        }
        let progress = if client.is_some() {
            Some("starting".into())
        } else if refused {
            Some("not allowed".into())
        } else if let Err(why) = &init {
            Some(why.clone())
        } else {
            Some(format!("{} not found", s.command))
        };
        // Why it isn't running, in its log too (D-1120).
        if client.is_none()
            && let Some(why) = &progress
        {
            log.error(&format!("Not started: {why}"));
        }
        self.servers.push(Server {
            root,
            spec,
            client,
            name: program_name(&s.command),
            progress,
            work: Vec::new(),
            work_started: HashMap::new(),
            long_work: false,
            quiescent: false,
            started: Instant::now(),
            crashes: Vec::new(),
            ready_after: None,
            log,
            stopped: false,
            legend: None,
            captures: HashMap::new(),
        });
        self.watch_start();
        Some(self.servers.len() - 1)
    }

    /// A wake when a server just started would time out (S25), so its
    /// time is checked even if nothing else happens.
    fn watch_start(&self) {
        if let (Some(limit), Some(w)) = (start_timeout(), self.waker.clone()) {
            let _ = std::thread::Builder::new()
                .name("lsp-start-timeout".into())
                .spawn(move || {
                    std::thread::sleep(limit + Duration::from_millis(200));
                    w.wake();
                });
        }
    }

    /// Each frame: match documents to servers, send edits, and request
    /// completion for the active editor if the user just typed.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        open_docs: &[(WidgetId, PathBuf)],
        changes: &HashMap<WidgetId, Vec<oxide_text::TextChange>>,
        active: Option<WidgetId>,
        waker: &Waker,
    ) {
        if self.waker.is_none() {
            self.waker = Some(waker.clone());
        }
        self.show_resuppressed(tree);
        // Servers that run in process start with the project (D-671):
        // they cost nothing much, and answer for its files before any is
        // open (links that follow a file moved).
        if !self.in_process_started
            && let Some(project) = self.project_root.clone()
        {
            self.in_process_started = true;
            for spec in 0..self.specs.len() {
                if self.specs[spec].companion.is_none()
                    && oxide_lsp::in_process(&self.specs[spec].command).is_some()
                {
                    let _ = self.start(spec, &project.join("_"), waker);
                }
            }
        }
        // Closed documents, and renamed ones (D-248): closed at their old
        // URI, opened again below at the new one.
        let gone: Vec<WidgetId> = self
            .docs
            .iter()
            .filter(|(id, doc)| {
                !open_docs
                    .iter()
                    .any(|(d, p)| d == *id && path_to_uri(p) == doc.uri)
            })
            .map(|(id, _)| *id)
            .collect();
        self.inspected
            .retain(|id, _| open_docs.iter().any(|(d, _)| d == id));
        self.local
            .retain(|id, _| open_docs.iter().any(|(d, _)| d == id));
        for id in gone {
            let doc = self.docs.remove(&id).unwrap();
            for d in std::iter::once(&doc).chain(&doc.companions) {
                if let Some(c) = &self.servers[d.server].client {
                    c.did_close(&d.uri);
                }
            }
            // Other views may keep the text (and its markers) alive.
            if let Some(e) = tree.get_mut_quiet::<EditorView>(id) {
                for (m, _) in doc.checked {
                    e.buffer.remove_marker(m);
                }
            }
        }
        // New documents.
        for (id, path) in open_docs {
            if self.docs.contains_key(id) {
                if !self.docs[id].companions_found {
                    self.open_companions(tree, *id, path, waker);
                }
                continue;
            }
            let Some(server) = self.server_for(path, waker) else {
                continue;
            };
            let Some(editor) = tree.get_mut_quiet::<EditorView>(*id) else {
                continue;
            };
            let uri = path_to_uri(path);
            let spec = self.servers[server].spec;
            let language = self.specs[spec].language_for(path);
            if let Some(c) = &self.servers[server].client {
                let indent = editor.buffer.format().indent;
                c.set_indent(&uri, indent.width as u32, !indent.tabs);
                c.did_open(&uri, language, 0, &editor.buffer.text());
            }
            let mut doc = Doc {
                server,
                uri,
                language,
                sent_version: editor.buffer.version(),
                doc_version: 0,
                pull: None,
                answered: false,
                tokens: None,
                diagnostics: Vec::new(),
                pulled: Vec::new(),
                checked: Vec::new(),
                saved: editor.buffer.saved_hash(),
                hints: None,
                hints_for: None,
                hint_edits: Vec::new(),
                folds: None,
                folds_for: None,
                companions: Vec::new(),
                companions_found: false,
            };
            doc.request_tokens(&self.servers[server]);
            self.docs.insert(*id, doc);
            self.open_companions(tree, *id, path, waker);
        }
        // Edits.
        for (id, doc) in &mut self.docs {
            let Some(editor) = tree.get_mut_quiet::<EditorView>(*id) else {
                continue;
            };
            // A document opened this frame was sent its current text, so
            // this frame's changes are already in it.
            if editor.buffer.version() == doc.sent_version {
                continue;
            }
            let Some(changes) = changes.get(id) else {
                continue;
            };
            doc.sent_version = editor.buffer.version();
            let power_save = self.power_save;
            let servers = &self.servers;
            let specs = &self.specs;
            let send = |d: &mut Doc| {
                d.doc_version += 1;
                let Some(c) = &servers[d.server].client else {
                    return;
                };
                // The indentation may have been changed (the status bar).
                let indent = editor.buffer.format().indent;
                c.set_indent(&d.uri, indent.width as u32, !indent.tabs);
                if c.wants_full_text() {
                    c.did_change_full(&d.uri, d.doc_version, &editor.buffer.text());
                } else {
                    c.did_change(&d.uri, d.doc_version, changes);
                }
                if let Some(p) = d.pull.take() {
                    c.cancel(p);
                }
                let wanted = specs[servers[d.server].spec]
                    .companion
                    .is_none_or(|c| c.diagnostics);
                d.pull = (wanted && !power_save && c.supports("diagnosticProvider"))
                    .then(|| c.pull_diagnostics(&d.uri, d.doc_version));
            };
            send(doc);
            for d in &mut doc.companions {
                d.sent_version = doc.sent_version;
                send(d);
            }
            doc.request_tokens(&self.servers[doc.server]);
        }
        self.request_hints(tree, active);
        self.request_folds(active);
        self.send_saves(tree);
        // Accepted items whose imports come with resolve.
        let queued: Vec<_> = self.completion.to_resolve.borrow_mut().drain(..).collect();
        for (editor, item, version, start) in queued {
            if let Some(doc) = self.docs.get(&self.primary(editor))
                && let Some(c) = &self.servers[doc.server].client
            {
                let id = c.resolve_completion(&item);
                self.resolving = Some((doc.server, id, editor, version, start));
            }
        }
        // The lookup's rows whose types come only when asked (D-1123).
        if let Some((editor, generation, items)) = self.completion.rows_to_describe(tree)
            && let Some(doc) = self.docs.get(&self.primary(editor))
            && let Some(c) = &self.servers[doc.server].client
        {
            if self.describing.len() > 200 {
                // Answers that never came.
                self.describing.clear();
            }
            for (i, item) in items {
                let id = c.resolve_completion(&item);
                self.describing.insert((doc.server, id), (generation, i));
            }
        }
        // Profiles' completion answered (D-720).
        self.poll_completion_sources(tree);
        // Completion for the active editor (as you type, or ⌃Space).
        let Some(active) = active else { return };
        let explicit = std::mem::take(&mut self.complete_now);
        let open = self.completion.is_open();
        let changed = self.completion.changed(tree, active);
        let Some(typed) = wants_completion(changed, explicit, self.auto_completion, open) else {
            return;
        };
        if let Some((s, id, ..)) = self.pending.take()
            && let Some(c) = &self.servers[s].client
        {
            c.cancel(id);
        }
        if !typed {
            return;
        }
        let sourced = self.ask_completion_source(tree, active);
        let Some(doc) = self.docs.get(&self.primary(active)) else {
            return;
        };
        let Some(client) = &self.servers[doc.server].client else {
            return;
        };
        let Some(editor) = tree.get_mut_quiet::<EditorView>(active) else {
            return;
        };
        let caret = editor.buffer.caret();
        let before = |n: usize| {
            editor
                .buffer
                .rope()
                .slice(caret.saturating_sub(n)..caret)
                .to_string()
        };
        let (start, trigger) = match editor.word_before_caret() {
            Some((start, _)) => (start, None),
            None if before(1) == "." => (caret, Some('.')),
            None if before(2) == "::" => (caret, Some(':')),
            // The server's own triggers (D-671: a Markdown link's `(`, `/`
            // and `#`).
            None if before(1).chars().next().is_some_and(|c| {
                c != '.' && c != ':' && client.trigger_characters().contains(&c)
            }) =>
            {
                (caret, before(1).chars().next())
            }
            None if explicit => (caret, None),
            // A profile's completion may still answer (D-720).
            None if sourced => return,
            None => {
                self.completion.close(tree);
                return;
            }
        };
        let id = client.completion(&doc.uri, editor.buffer.utf16_position(caret), trigger);
        self.pending = Some((
            doc.server,
            id,
            active,
            start,
            caret,
            editor.buffer.version(),
        ));
    }

    /// Open document `id` on its companion servers (D-519), once after it
    /// opens or one of them restarts.
    fn open_companions(&mut self, tree: &mut WidgetTree, id: WidgetId, path: &Path, waker: &Waker) {
        let servers = self.companions_for(path, waker);
        let Some(editor) = tree.get_mut_quiet::<EditorView>(id) else {
            return;
        };
        let Some(doc) = self.docs.get_mut(&id) else {
            return;
        };
        doc.companions_found = true;
        for server in servers {
            if doc.companions.iter().any(|d| d.server == server) {
                continue;
            }
            let language = self.specs[self.servers[server].spec].language_for(path);
            if let Some(c) = &self.servers[server].client {
                let indent = editor.buffer.format().indent;
                c.set_indent(&doc.uri, indent.width as u32, !indent.tabs);
                c.did_open(&doc.uri, language, 0, &editor.buffer.text());
            }
            doc.companions.push(Doc {
                server,
                uri: doc.uri.clone(),
                language,
                sent_version: editor.buffer.version(),
                doc_version: 0,
                pull: None,
                answered: false,
                tokens: None,
                diagnostics: Vec::new(),
                pulled: Vec::new(),
                checked: Vec::new(),
                saved: doc.saved,
                hints: None,
                hints_for: None,
                hint_edits: Vec::new(),
                folds: None,
                folds_for: None,
                companions: Vec::new(),
                companions_found: true,
            });
        }
    }

    /// Close the lookup and forget the request on its way (another popup
    /// takes its place: Insert Live Template, D-627).
    pub fn cancel_completion(&mut self, tree: &mut WidgetTree) {
        if let Some((s, id, ..)) = self.pending.take()
            && let Some(c) = &self.servers[s].client
        {
            c.cancel(id);
        }
        self.completion.close(tree);
    }

    /// Drain every server's events (on wake and each frame).
    pub fn poll(&mut self, tree: &mut WidgetTree) {
        // A server that hasn't answered `initialize` in time (S25): given
        // up on, saying so.
        if let Some(limit) = start_timeout() {
            for s in &mut self.servers {
                if s.client.is_some()
                    && s.progress.as_deref() == Some("starting")
                    && s.started.elapsed() > limit
                {
                    s.progress = Some(format!(
                        "failed: it didn't start within {} s",
                        limit.as_secs()
                    ));
                    s.log.error(&format!(
                        "It didn't start within {} s: stopped",
                        limit.as_secs()
                    ));
                    if let Some(old) = s.client.take() {
                        let _ = std::thread::Builder::new()
                            .name("lsp-shutdown".into())
                            .spawn(move || drop(old));
                    }
                    self.notices.push(format!(
                        "{} didn't start within {} s",
                        s.name,
                        limit.as_secs()
                    ));
                }
            }
        }
        for s in 0..self.servers.len() {
            let events = match &self.servers[s].client {
                Some(c) => c.events(),
                None => continue,
            };
            for event in latest_diagnostics(events) {
                // A check's diagnostics stream in: shown at most every
                // `PUSHED_EVERY`, the latest set for each file (D-203).
                if let LspEvent::Diagnostics {
                    uri, pulled: false, ..
                } = &event
                {
                    if self.pushed_at.is_some_and(|t| t.elapsed() < PUSHED_EVERY) {
                        self.held.retain(|(hs, e)| {
                            *hs != s
                                || !matches!(e, LspEvent::Diagnostics { uri: u, .. } if u == uri)
                        });
                        self.held.push((s, event));
                        continue;
                    }
                    self.pushed_at = Some(Instant::now());
                }
                self.handle(tree, s, event);
            }
        }
        let Some(at) = self.pushed_at.filter(|_| !self.held.is_empty()) else {
            return;
        };
        let due = at + PUSHED_EVERY;
        let now = Instant::now();
        if now >= due {
            self.pushed_at = Some(now);
            self.held_timer = false;
            for (s, event) in std::mem::take(&mut self.held) {
                self.handle(tree, s, event);
            }
        } else if !self.held_timer
            && let Some(waker) = self.waker.clone()
        {
            // Back then to show the rest, even if nothing else comes.
            self.held_timer = true;
            std::thread::spawn(move || {
                std::thread::sleep(due - now);
                waker.wake();
            });
        }
    }

    /// Tell servers about documents saved since the last look
    /// (`didSave`; rust-analyzer then runs `cargo clippy`, D-125), and
    /// keep the saved text for mapping what it finds. Called each frame
    /// and right after saving on switching apps.
    pub fn send_saves(&mut self, tree: &mut WidgetTree) {
        for (id, doc) in &mut self.docs {
            let Some(e) = tree.get_mut_quiet::<EditorView>(*id) else {
                continue;
            };
            let Some(hash) = e.buffer.saved_hash() else {
                continue;
            };
            if doc.saved == Some(hash) {
                continue;
            }
            doc.saved = Some(hash);
            self.saves += 1;
            if let Some(c) = &self.servers[doc.server].client {
                c.did_save(&doc.uri);
                self.project_generation += 1;
            }
            for d in &doc.companions {
                if let Some(c) = &self.servers[d.server].client {
                    c.did_save(&d.uri);
                }
            }
        }
    }

    /// What a big file's suppressions found on a worker call (D-715): the
    /// file's problems shown again on the next frame.
    fn resuppress_later(&self, path: &Path) -> Option<std::sync::Arc<dyn Fn() + Send + Sync>> {
        let waker = self.waker.clone();
        let list = self.resuppressed.clone();
        let path = path.to_path_buf();
        Some(std::sync::Arc::new(move || {
            list.lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(path.clone());
            if let Some(w) = &waker {
                w.wake();
            }
        }))
    }

    /// Files whose suppressions came from a worker: their problems shown
    /// again (each frame; cheap when there are none).
    fn show_resuppressed(&mut self, tree: &mut WidgetTree) {
        let paths: Vec<PathBuf> =
            std::mem::take(&mut *self.resuppressed.lock().unwrap_or_else(|e| e.into_inner()));
        if paths.is_empty() {
            return;
        }
        let ids: Vec<WidgetId> = self
            .inspected
            .keys()
            .chain(self.docs.keys())
            .copied()
            .filter(|id| {
                tree.get_mut_quiet::<EditorView>(*id)
                    .and_then(|e| e.path.clone())
                    .is_some_and(|p| paths.contains(&p))
            })
            .collect();
        let mut seen = Vec::new();
        for id in ids {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            match self.local.get(&id).and_then(|s| s.first().cloned()) {
                Some((source, found)) if !self.docs.contains_key(&id) => {
                    self.set_local(tree, id, source, found);
                }
                _ => self.show_diagnostics(tree, id),
            }
        }
    }

    /// Show a document's problems (pulled and checked, without
    /// duplicates) in its editor and the other views of it.
    fn show_diagnostics(&mut self, tree: &mut WidgetTree, id: WidgetId) {
        let Some(all) = self.raw_of(tree, id) else {
            return;
        };
        if !self.docs.contains_key(&id) {
            return;
        }
        let Some(editor) = tree.get_mut_quiet::<EditorView>(id) else {
            return;
        };
        self.diagnostics_generation += 1;
        // Where each shows: one line lookup each (D-206).
        let rope = editor.buffer.rope().clone();
        let path = editor.path.clone().unwrap_or_default();
        let later = self.resuppress_later(&path);
        let (all, converted) = resolve(&self.resolver, &path, &rope, all, later);
        self.marks.push((id, mark_rows(&rope, &all)));
        if let Some(doc) = self.docs.get_mut(&id) {
            doc.diagnostics = all;
        }
        let others: Vec<WidgetId> = self
            .aliases
            .iter()
            .filter(|(_, p)| **p == id)
            .map(|(v, _)| *v)
            .collect();
        for v in others {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(v) {
                for r in e.set_diagnostics(converted.clone()) {
                    tree.invalidate(r);
                }
            }
        }
        if let Some(editor) = tree.get_mut_quiet::<EditorView>(id) {
            for r in editor.set_diagnostics(converted) {
                tree.invalidate(r);
            }
        }
    }

    fn pull_all(&mut self, server: usize) {
        let Some(c) = &self.servers[server].client else {
            return;
        };
        if self.power_save {
            return;
        }
        if self.specs[self.servers[server].spec]
            .companion
            .is_some_and(|c| !c.diagnostics)
        {
            return;
        }
        let pull = |doc: &mut Doc| {
            if let Some(p) = doc.pull.take() {
                c.cancel(p);
            }
            doc.pull = c
                .supports("diagnosticProvider")
                .then(|| c.pull_diagnostics(&doc.uri, doc.doc_version));
        };
        for doc in self.docs.values_mut() {
            if doc.server == server {
                pull(doc);
            }
            for d in doc.companions.iter_mut().filter(|d| d.server == server) {
                pull(d);
            }
        }
    }

    /// Search every running server's workspace symbols for `query`,
    /// cancelling the previous search. Answers arrive in
    /// `symbol_results`; returns the requests sent.
    /// `libraries`: libraries' symbols too, from servers that need asking
    /// (`LanguageServer::library_symbols`; D-904).
    pub fn workspace_symbols(&mut self, query: &str, libraries: bool) -> Vec<(usize, RequestId)> {
        self.cancel_symbols();
        for (s, server) in self.servers.iter().enumerate() {
            if let Some(c) = &server.client {
                let extra = libraries
                    .then(|| self.specs.get(server.spec))
                    .flatten()
                    .and_then(|spec| spec.library_symbols.as_ref());
                self.symbol_requests
                    .push((s, c.workspace_symbols_with(query, extra)));
            }
        }
        self.symbol_requests.clone()
    }

    /// Ask the editor's server where the symbol at the caret is defined
    /// (or implemented, or its type). Call after `sync`, so the server
    /// has the text on screen. False if no server serves the editor.
    pub fn goto(&mut self, tree: &mut WidgetTree, kind: Goto, editor: WidgetId) -> bool {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let Some(c) = &self.servers[doc.server].client else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        if let Some((s, id, ..)) = self.goto_pending.take()
            && let Some(old) = &self.servers[s].client
        {
            old.cancel(id);
        }
        let caret = e.buffer.caret();
        let id = c.goto(kind, &doc.uri, e.buffer.utf16_position(caret));
        self.goto_pending = Some((doc.server, id, editor, e.buffer.version(), caret));
        self.goto_kind = kind;
        true
    }

    /// The signature of the call around `editor`'s caret (Parameter
    /// Info); `trigger` is the character just typed, if any. The answer
    /// lands in `signature_result`. False if no server serves it.
    pub fn signature_help(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        trigger: Option<char>,
        retrigger: bool,
    ) -> bool {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let Some(c) = &self.servers[doc.server].client else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        if let Some((s, id, ..)) = self.signature_pending.take()
            && let Some(old) = &self.servers[s].client
        {
            old.cancel(id);
        }
        let caret = e.buffer.caret();
        let id = c.signature_help(&doc.uri, e.buffer.utf16_position(caret), trigger, retrigger);
        self.signature_pending = Some((doc.server, id, editor, e.buffer.version(), caret));
        true
    }

    /// Ask for code actions (⌥Enter) at the caret or selection, with the
    /// problems there as context. Call after the frame's sync. False if no
    /// server serves the editor.
    /// Ask the editor's server for code actions at the caret for the
    /// intention bulb (D-508), apart from ⌥Enter's request (a newer one
    /// cancels the older). The answer lands in `bulb_result`. False if no
    /// server serves it.
    pub fn code_actions_for_bulb(&mut self, tree: &mut WidgetTree, editor: WidgetId) -> bool {
        let saved = self.actions_pending.take();
        // Not a request of the user's: no on-demand companion for it.
        let asked = self.ask_actions(tree, editor);
        if let Some(old) = self.bulb_pending.take() {
            self.cancel_actions(old);
        }
        self.bulb_pending = std::mem::replace(&mut self.actions_pending, saved).filter(|_| asked);
        asked
    }

    fn cancel_actions(&self, ask: ActionsAsk) {
        for (s, id) in ask.asks {
            if let Some(c) = &self.servers[s].client {
                c.cancel(id);
            }
        }
    }

    /// The servers of `editor`'s document: its main one, then its
    /// companions (D-519); Language Services' "Running on Current File"
    /// (D-1120).
    pub fn servers_of(&self, editor: WidgetId) -> Vec<usize> {
        self.docs
            .get(&self.primary(editor))
            .map_or_else(Vec::new, |d| {
                std::iter::once(d.server)
                    .chain(d.companions.iter().map(|c| c.server))
                    .collect()
            })
    }

    /// Ask every server of the editor's document for code actions at the
    /// selection (D-519: companions too); the answers are merged into
    /// `actions_result`. False if no server serves it. Asked by the user
    /// (⌥Enter, Refactor This): on-demand companions for the file start
    /// (D-1070), and their actions join from the next request.
    pub fn code_actions(&mut self, tree: &mut WidgetTree, editor: WidgetId) -> bool {
        self.demand_companions(editor);
        self.ask_actions(tree, editor)
    }

    /// Start the on-demand companions (D-1070) for `editor`'s file that
    /// would serve it, saying so: they start on the next sync, as a
    /// companion that restarted does.
    fn demand_companions(&mut self, editor: WidgetId) {
        let Some(path) = self
            .docs
            .get(&self.primary(editor))
            .and_then(|d| oxide_lsp::uri_to_path(&d.uri))
        else {
            return;
        };
        let Some(ext) = crate::language::file_ext(&path) else {
            return;
        };
        let wanted: Vec<usize> = (0..self.specs.len())
            .filter(|i| !self.demanded.contains(i))
            .filter(|&i| {
                let s = &self.specs[i];
                s.companion.is_some_and(|c| c.on_demand)
                    && s.extensions.contains(&ext.as_str())
                    && (s.root_for)(&path).is_some()
            })
            .collect();
        if wanted.is_empty() {
            return;
        }
        for i in wanted {
            self.demanded.insert(i);
            self.notices.push(format!(
                "Starting {} for more actions: they're listed once it's ready",
                self.specs[i].command
            ));
        }
        for d in self.docs.values_mut() {
            d.companions_found = false;
        }
    }

    /// [`Self::code_actions`] without starting anything.
    fn ask_actions(&mut self, tree: &mut WidgetTree, editor: WidgetId) -> bool {
        if let Some(old) = self.actions_pending.take() {
            self.cancel_actions(old);
        }
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let r = e.buffer.sel.range();
        let (start, end) = (
            e.buffer.utf16_position(r.start),
            e.buffer.utf16_position(r.end),
        );
        // Problems on the lines asked about.
        let near: Vec<_> = doc
            .diagnostics
            .iter()
            .filter(|d| d.range.start.line <= end.0 && d.range.end.line >= start.0)
            .cloned()
            .collect();
        let asks: Vec<(usize, RequestId)> = std::iter::once(doc)
            .chain(&doc.companions)
            .filter_map(|d| {
                let c = self.servers[d.server].client.as_ref()?;
                Some((d.server, c.code_actions(&d.uri, (start, end), &near)))
            })
            .collect();
        if asks.is_empty() {
            return false;
        }
        self.actions_pending = Some(ActionsAsk {
            asks,
            got: Vec::new(),
            editor,
            version: e.buffer.version(),
            caret: e.buffer.caret(),
        });
        true
    }

    /// Fix All (D-710): ask the editor's server for the quick fixes of
    /// each of `problems` (one request each, the problem its context);
    /// the answers land in `fix_all_result`. False if no server serves it.
    pub fn fix_all(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        problems: &[oxide_lsp::Diagnostic],
    ) -> bool {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let Some(c) = self.servers[doc.server].client.as_ref() else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let asks = problems
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let range = (
                    (d.range.start.line, d.range.start.character),
                    (d.range.end.line, d.range.end.character),
                );
                (
                    doc.server,
                    c.code_actions(&doc.uri, range, std::slice::from_ref(d)),
                    i,
                )
            })
            .collect();
        self.fix_all_pending = Some(FixAllAsk {
            editor,
            version: e.buffer.version(),
            asks,
            got: vec![Vec::new(); problems.len()],
            resolving: Vec::new(),
        });
        true
    }

    /// A Fix All request answered (or failed: no fixes).
    fn fix_all_answered(&mut self, s: usize, id: RequestId, actions: Vec<CodeAction>) -> bool {
        let Some(f) = self.fix_all_pending.as_mut() else {
            return false;
        };
        let Some(k) = f.asks.iter().position(|a| (a.0, a.1) == (s, id)) else {
            return false;
        };
        let (_, _, i) = f.asks.remove(k);
        f.got[i] = actions
            .into_iter()
            .map(|mut a| {
                a.server = s;
                a
            })
            .collect();
        if f.asks.is_empty() {
            // Each problem's fix chosen; those that came without their
            // edit resolved first (D-719).
            f.got = crate::inspect::choose_fixes(&f.got)
                .into_iter()
                .map(|c| c.into_iter().collect())
                .collect();
            let mut resolving = Vec::new();
            for (i, list) in f.got.iter().enumerate() {
                if let Some(a) = list.first()
                    && a.edit.is_none()
                    && let Some(c) = self.servers.get(a.server).and_then(|x| x.client.as_ref())
                {
                    resolving.push((a.server, c.resolve_code_action(&a.raw), i));
                }
            }
            f.resolving = resolving;
            self.fix_all_done();
        }
        true
    }

    /// Fix All's result, once nothing is out.
    fn fix_all_done(&mut self) {
        if self
            .fix_all_pending
            .as_ref()
            .is_some_and(|f| f.asks.is_empty() && f.resolving.is_empty())
        {
            let f = self.fix_all_pending.take().expect("there");
            self.fix_all_result = Some((f.editor, f.version, f.got));
        }
    }

    /// A chosen fix resolved (`None`: it failed, so no fix for that
    /// problem). Whether it was Fix All's.
    fn fix_all_resolved(&mut self, s: usize, id: RequestId, action: Option<CodeAction>) -> bool {
        let Some(f) = self.fix_all_pending.as_mut() else {
            return false;
        };
        let Some(k) = f.resolving.iter().position(|a| (a.0, a.1) == (s, id)) else {
            return false;
        };
        let (_, _, i) = f.resolving.remove(k);
        f.got[i] = action
            .filter(|a| a.edit.is_some())
            .map(|mut a| {
                a.server = s;
                a
            })
            .into_iter()
            .collect();
        self.fix_all_done();
        true
    }

    /// Server `s` answered `id` (empty if it failed): once every server
    /// asked has, the merged list is the result.
    fn actions_answered(
        &mut self,
        tree: &mut WidgetTree,
        s: usize,
        id: RequestId,
        actions: Vec<CodeAction>,
    ) {
        if let Some(b) = self.bulb_pending.as_mut()
            && b.answer(s, id, actions.clone())
        {
            if b.asks.is_empty() {
                let mut b = self.bulb_pending.take().expect("there");
                let all = b.merged(&self.servers_of(b.editor));
                self.bulb_result = Some((b.editor, b.version, b.caret, all));
            }
            return;
        }
        let Some(a) = self.actions_pending.as_mut() else {
            return;
        };
        if !a.answer(s, id, actions) || !a.asks.is_empty() {
            return;
        }
        let mut a = self.actions_pending.take().expect("there");
        let all = a.merged(&self.servers_of(a.editor));
        if let Some(e) = tree.get_mut_quiet::<EditorView>(a.editor)
            && e.buffer.version() == a.version
            && e.buffer.caret() == a.caret
        {
            self.actions_result = Some((a.editor, all));
        }
    }

    /// Run a chosen action's command on the server that offered it
    /// (D-519): its edits come back as `applied_edits`.
    pub fn run_command(&mut self, action: &CodeAction) -> bool {
        let (Some(command), Some(c)) = (
            action.command(),
            self.servers
                .get(action.server)
                .and_then(|s| s.client.as_ref()),
        ) else {
            return false;
        };
        let id = c.execute_command(command);
        self.commands_pending.push((action.server, id));
        true
    }

    /// Ask what can be renamed at the caret (⇧F6). Call after the
    /// frame's sync. False if no server serves the editor.
    pub fn prepare_rename(&mut self, tree: &mut WidgetTree, editor: WidgetId) -> bool {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let Some(c) = &self.servers[doc.server].client else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let caret = e.buffer.caret();
        let id = c.prepare_rename(&doc.uri, e.buffer.utf16_position(caret));
        self.rename_pending = Some((doc.server, id, editor, e.buffer.version(), caret));
        true
    }

    /// Rename what's at `at` (LSP) to `name`; the edits land in
    /// `rename_edit`, or the reason in `rename_error`.
    pub fn rename(&mut self, tree: &mut WidgetTree, editor: WidgetId, at: (u32, u32), name: &str) {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return;
        };
        let Some(c) = &self.servers[doc.server].client else {
            return;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let id = c.rename(&doc.uri, at, name);
        self.renaming = Some((doc.server, id, editor, e.buffer.version()));
    }

    /// Files or folders about to move, (from, to) (D-248): every running
    /// server that wants to hear about it (and whose project holds them) is
    /// asked for its edits, which land in `will_rename_results`. The
    /// requests sent.
    pub fn will_rename(&mut self, moves: &[(PathBuf, PathBuf)]) -> Vec<(usize, RequestId)> {
        let mut sent = Vec::new();
        for (i, server) in self.servers.iter().enumerate() {
            let Some(c) = &server.client else { continue };
            let files: Vec<(String, String)> = moves
                .iter()
                .filter(|(from, _)| from.starts_with(&server.root))
                .map(|(from, to)| (path_to_uri(from), path_to_uri(to)))
                .collect();
            if files.is_empty() || !c.handles_will_rename() {
                continue;
            }
            sent.push((i, c.will_rename_files(&files)));
        }
        self.will_rename_pending.extend(sent.iter().copied());
        sent
    }

    /// Files other apps changed on disk (the watcher's batches, D-117):
    /// told to running servers that want them (`LanguageServer::watch_files`):
    /// every change in its project to one that's told of all (D-478); to
    /// one that registered watchers, those they match, excluded folders'
    /// included where it named them, matched and sent on a worker in the
    /// order they came (an install brings tens of thousands; D-1122).
    pub fn files_changed(&self, changes: crate::watch::Changes) {
        let mut registered = Vec::new();
        for server in &self.servers {
            let Some(c) = &server.client else { continue };
            let Some(spec) = self.specs.get(server.spec) else {
                continue;
            };
            match spec.watch_files {
                FileWatch::Own => {}
                FileWatch::Project => {
                    let ours: Vec<(String, oxide_lsp::DiskChange)> = changes
                        .paths
                        .iter()
                        .filter(|p| p.starts_with(&server.root))
                        // Changed or deleted, as it always was (D-478).
                        .map(|p| {
                            let gone = changes.kind(p) == oxide_lsp::DiskChange::Deleted;
                            let kind = if gone {
                                oxide_lsp::DiskChange::Deleted
                            } else {
                                oxide_lsp::DiskChange::Changed
                            };
                            (path_to_uri(p), kind)
                        })
                        .collect();
                    if !ours.is_empty() {
                        c.did_change_files(&ours);
                    }
                }
                FileWatch::Registered if c.watches_files() => {
                    registered.push(c.file_notifier());
                }
                FileWatch::Registered => {}
            }
        }
        if registered.is_empty() || (changes.paths.is_empty() && changes.hidden.is_empty()) {
            return;
        }
        let jobs = self.file_jobs.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<FileJob>();
            let _ = std::thread::Builder::new()
                .name("lsp-file-changes".into())
                .spawn(move || {
                    for (notifiers, changes) in rx {
                        let all = changes.all();
                        for n in notifiers {
                            n.send(&all);
                        }
                    }
                });
            tx
        });
        let _ = jobs.send((registered, changes));
    }

    /// The folders running servers asked to have watched (D-1122), shared
    /// with the project's watcher when they change, so it collects what
    /// they want from excluded folders.
    pub fn share_watched_folders(&mut self, wanted: &crate::watch::Wanted) {
        let generations: Vec<Option<u64>> = self
            .servers
            .iter()
            .map(|s| s.client.as_ref().map(LspClient::watchers_generation))
            .collect();
        if self.watched_generations == generations {
            return;
        }
        self.watched_generations = generations;
        let mut folders: Vec<PathBuf> = self
            .servers
            .iter()
            .filter_map(|s| s.client.as_ref())
            .flat_map(|c| c.watched_folders())
            .collect();
        folders.sort();
        folders.dedup();
        *wanted.write().unwrap_or_else(|e| e.into_inner()) = folders;
    }

    /// Files or folders moved, (from, to) (D-248): told to every running
    /// server whose project held them.
    /// Also the files themselves, created where they went and deleted
    /// where they were (a folder's, each), so a server that watches files
    /// itself has them before the edits naming them reach it.
    pub fn did_rename(&self, moves: &[(PathBuf, PathBuf)]) {
        for server in &self.servers {
            let Some(c) = &server.client else { continue };
            let ours: Vec<&(PathBuf, PathBuf)> = moves
                .iter()
                .filter(|(from, _)| from.starts_with(&server.root))
                .collect();
            if ours.is_empty() {
                continue;
            }
            let files: Vec<(String, String)> = ours
                .iter()
                .map(|(from, to)| (path_to_uri(from), path_to_uri(to)))
                .collect();
            c.did_rename_files(&files);
            let (mut created, mut deleted) = (Vec::new(), Vec::new());
            for (from, to) in ours {
                for file in files_under(to) {
                    let rest = file.strip_prefix(to).unwrap_or(Path::new(""));
                    deleted.push(path_to_uri(&from.join(rest)));
                    created.push(path_to_uri(&file));
                }
            }
            c.did_change_watched_files(&created, &deleted);
        }
    }

    /// Reformat Code (D-124): the selection if there is one, else the
    /// whole document. False if no server has it.
    /// Who formats `doc`: a running companion whose spec says it formats
    /// (D-910), else the main server, else another companion, each only if
    /// it offers formatting.
    fn formatter_of<'a>(&self, doc: &'a Doc) -> Option<&'a Doc> {
        let offers = |d: &&Doc| {
            self.servers[d.server]
                .client
                .as_ref()
                .is_some_and(|c| c.supports("documentFormattingProvider"))
        };
        let formatting_companion = |d: &&Doc| {
            self.specs
                .get(self.servers[d.server].spec)
                .and_then(|s| s.companion)
                .is_some_and(|c| c.formats)
        };
        doc.companions
            .iter()
            .filter(formatting_companion)
            .find(offers)
            .or_else(|| std::iter::once(doc).chain(&doc.companions).find(offers))
    }

    /// The Fix Alls `editor`'s companions offer (D-910): each server and
    /// its kind; on save, only those whose setting asks for it; `only` a
    /// kind's.
    pub fn fix_kinds(
        &self,
        editor: WidgetId,
        on_save: bool,
        only: Option<&str>,
        settings: &crate::settings::Settings,
    ) -> Vec<(usize, &'static str)> {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return Vec::new();
        };
        doc.companions
            .iter()
            .filter(|d| self.servers[d.server].client.is_some())
            .filter_map(|d| {
                let fix = self
                    .specs
                    .get(self.servers[d.server].spec)?
                    .companion?
                    .fix_all?;
                let asked = match only {
                    Some(k) => fix.kind == k,
                    None => !on_save || settings.bool(fix.on_save),
                };
                asked.then_some((d.server, fix.kind))
            })
            .collect()
    }

    /// Ask server `server` for `editor`'s code actions of `kind` over the
    /// whole file (D-910). The answer lands in `fix_result`.
    pub fn ask_fix(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        server: usize,
        kind: &str,
    ) -> bool {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let Some(d) = std::iter::once(doc)
            .chain(&doc.companions)
            .find(|d| d.server == server)
        else {
            return false;
        };
        let Some(c) = self.servers.get(server).and_then(|s| s.client.as_ref()) else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let end = e.buffer.utf16_position(e.buffer.len_chars());
        let id = c.code_actions_only(&d.uri, ((0, 0), end), &[kind]);
        self.fix_pending = Some((server, id, editor, e.buffer.version()));
        true
    }

    pub fn format(&mut self, tree: &mut WidgetTree, editor: WidgetId) -> bool {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        // A companion that formats in its place (D-910: Biome, oxfmt), the
        // main server, or a companion that formats when it can't (D-519:
        // Ruff beside a type checker).
        let doc = self.formatter_of(doc).unwrap_or(doc);
        let Some(c) = &self.servers[doc.server].client else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let sel = e.buffer.selected_range();
        let range = (!sel.is_empty()).then(|| {
            (
                e.buffer.utf16_position(sel.start),
                e.buffer.utf16_position(sel.end),
            )
        });
        let id = c.formatting(&doc.uri, range);
        self.formatting = Some((doc.server, id, editor, e.buffer.version(), range.is_some()));
        true
    }

    /// Reformat chars `range` of `editor` (a live template that went in,
    /// D-645), quietly: only by range formatting, never the whole file,
    /// and only from a server that offers it. False if none does.
    pub fn format_template(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        range: std::ops::Range<usize>,
    ) -> bool {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let servers = &self.servers;
        let formats = |d: &&Doc| {
            servers[d.server]
                .client
                .as_ref()
                .is_some_and(|c| c.supports("documentRangeFormattingProvider"))
        };
        let Some(doc) = std::iter::once(doc).chain(&doc.companions).find(formats) else {
            return false;
        };
        let Some(c) = &self.servers[doc.server].client else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let range = (
            e.buffer.utf16_position(range.start),
            e.buffer.utf16_position(range.end),
        );
        let id = c.formatting(&doc.uri, Some(range));
        self.template_formatting = Some((doc.server, id, editor, e.buffer.version()));
        true
    }

    /// Reformat `editor`'s file (its selection, if `selection` and it has
    /// one), for saving or Reformat File (D-593): the answer lands in
    /// `save_format_result`, quietly (no notices). False if no server
    /// formats it.
    pub fn save_format(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        selection: bool,
    ) -> bool {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let Some(doc) = self.formatter_of(doc) else {
            return false;
        };
        let Some(c) = &self.servers[doc.server].client else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let sel = e.buffer.selected_range();
        let range = (selection && !sel.is_empty()).then(|| {
            (
                e.buffer.utf16_position(sel.start),
                e.buffer.utf16_position(sel.end),
            )
        });
        let id = c.formatting(&doc.uri, range);
        self.save_formatting = Some((doc.server, id, editor, e.buffer.version()));
        true
    }

    /// Optimize Imports (D-593): the code actions over the whole file,
    /// for the one that optimizes imports: titled `title` (a language's,
    /// e.g. a quick fix removing unused imports), else of the standard
    /// kind `source.organizeImports`. The answer lands in
    /// `imports_result`. False if no server serves the file.
    pub fn optimize_imports(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        title: Option<&'static str>,
    ) -> bool {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let Some(c) = &self.servers[doc.server].client else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let end = e.buffer.utf16_position(e.buffer.len_chars());
        let id = c.code_actions(&doc.uri, ((0, 0), end), &[]);
        self.imports_pending = Some((doc.server, id, editor, e.buffer.version(), title));
        true
    }

    /// Ask `editor`'s server `method` about the caret (D-595), its params
    /// made by `params` from the document's URI and the caret's place
    /// (line, UTF-16 column). The answer lands in `request_result`, for
    /// this text only. False if no server serves the file.
    pub fn request_at_caret(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        method: &str,
        params: fn(&str, (u32, u32)) -> serde_json::Value,
        asked: Asked,
    ) -> bool {
        if let Some((s, id, ..)) = self.request_pending.take()
            && let Some(c) = &self.servers[s].client
        {
            c.cancel(id);
        }
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let Some(c) = &self.servers[doc.server].client else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let at = e.buffer.utf16_position(e.buffer.caret());
        let id = c.request(method, params(&doc.uri, at));
        self.request_pending = Some((doc.server, id, editor, e.buffer.version(), asked));
        true
    }

    /// A running server for `path`'s language whose project holds it
    /// (D-612): one to ask about a file no editor has open.
    pub fn running_for(&self, path: &Path) -> Option<usize> {
        let ext = crate::language::file_ext(path)?;
        self.servers.iter().position(|s| {
            s.client.is_some()
                && path.starts_with(&s.root)
                && self.specs.get(s.spec).is_some_and(|sp| {
                    sp.companion.is_none() && sp.extensions.contains(&ext.as_str())
                })
        })
    }

    /// The servers running (indices), for questions about the whole
    /// project (D-692: workspace symbols).
    pub fn running_servers(&self) -> Vec<usize> {
        (0..self.servers.len())
            .filter(|&s| self.servers[s].client.is_some())
            .collect()
    }

    /// Whether server `s` is up and has nothing under way (D-692).
    pub fn server_quiet(&self, s: usize) -> bool {
        self.servers
            .get(s)
            .is_some_and(|x| x.client.is_some() && x.quiescent && x.work.is_empty())
    }

    /// The server `editor`'s document is open with, if any.
    pub fn server_of(&self, editor: WidgetId) -> Option<usize> {
        self.docs.get(&self.primary(editor)).map(|d| d.server)
    }

    /// Ask server `server` anything by id (D-596); the answer lands in
    /// `answers`. `None` if the server isn't running.
    pub fn ask(
        &mut self,
        server: usize,
        method: &str,
        params: serde_json::Value,
    ) -> Option<RequestId> {
        let c = self.servers.get(server)?.client.as_ref()?;
        let id = c.request(method, params);
        self.asked.push((server, id));
        Some(id)
    }

    /// Stop waiting for `ids` (the hierarchy shown was replaced).
    pub fn forget(&mut self, ids: &[(usize, RequestId)]) {
        for (s, id) in self.asked.extract_if(.., |a| ids.contains(a)) {
            if let Some(c) = self.servers.get(s).and_then(|x| x.client.as_ref()) {
                c.cancel(id);
            }
        }
    }

    /// Whether a chosen action's edit is still being asked for.
    pub fn resolving_busy(&self) -> bool {
        self.resolving.is_some()
    }

    /// Fill in a chosen action's edit; the answer lands in
    /// `action_resolved` if the text hasn't changed.
    pub fn resolve_code_action(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        action: &CodeAction,
    ) {
        // On the server that offered it (D-519).
        let s = action.server;
        let Some(c) = self.servers.get(s).and_then(|x| x.client.as_ref()) else {
            return;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let id = c.resolve_code_action(&action.raw);
        self.action_resolving = Some((s, id, editor, e.buffer.version()));
    }

    /// Resolve `action` for ⌥Enter's preview of row `tag` (D-506): the
    /// previous one, if still unanswered, is cancelled. The answer lands
    /// in `preview_resolved`.
    pub fn resolve_for_preview(&mut self, editor: WidgetId, action: &CodeAction, tag: u64) {
        if let Some((s, id, _)) = self.preview_resolving.take()
            && let Some(c) = &self.servers[s].client
        {
            c.cancel(id);
        }
        let _ = editor;
        let s = action.server;
        let Some(c) = self.servers.get(s).and_then(|x| x.client.as_ref()) else {
            return;
        };
        let id = c.resolve_code_action(&action.raw);
        self.preview_resolving = Some((s, id, tag));
    }

    /// The open editor showing `uri`, and whether its text is still what
    /// the server computed an edit for (`version`, if the server said;
    /// either way nothing typed since the last sync).
    pub fn open_doc(
        &self,
        tree: &mut WidgetTree,
        uri: &str,
        version: Option<i64>,
    ) -> Option<(WidgetId, bool)> {
        let (&editor, doc) = self.docs.iter().find(|(_, d)| d.uri == uri)?;
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let current =
            version.is_none_or(|v| v == doc.doc_version) && e.buffer.version() == doc.sent_version;
        Some((editor, current))
    }

    /// The view a document is registered under, for any view of it.
    fn primary(&self, editor: WidgetId) -> WidgetId {
        self.aliases.get(&editor).copied().unwrap_or(editor)
    }

    /// The type hints on `line` that the server can write into the code
    /// (D-533): their labels and edits, for the text the editor shows.
    pub fn hint_edits(&self, editor: WidgetId, line: u32) -> Vec<(String, HintEdits)> {
        self.docs
            .get(&self.primary(editor))
            .filter(|d| d.hints_for.is_some_and(|(v, _)| v == d.doc_version))
            .map(|d| {
                d.hint_edits
                    .iter()
                    .filter(|(l, ..)| *l == line)
                    .map(|(_, label, edits)| (label.clone(), edits.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The language (LSP language id) of the editor's document.
    pub fn language_of(&self, editor: WidgetId) -> Option<&str> {
        let doc = self.docs.get(&self.primary(editor))?;
        Some(doc.language)
    }

    /// The URI the editor's document has on its server.
    pub fn uri_of(&self, editor: WidgetId) -> Option<String> {
        self.docs.get(&self.primary(editor)).map(|d| d.uri.clone())
    }

    /// Where the symbol at `at` (line, UTF-16 column) of `uri` is defined,
    /// asking the server that serves `via` (any file it knows: a library
    /// source too). Returns a tag; the answer lands in `lookup_results`.
    pub fn lookup(&mut self, via: WidgetId, uri: &str, at: (u32, u32)) -> Option<u64> {
        let server = self.docs.get(&self.primary(via))?.server;
        let c = self.servers[server].client.as_ref()?;
        let id = c.goto(Goto::Definition, uri, at);
        let tag = self.next_tag;
        self.next_tag += 1;
        self.lookups_pending.push((server, id, tag));
        Some(tag)
    }

    /// Count the usages of the symbol at `at` (line, UTF-16 column) in
    /// `editor`'s document (D-481): its references, not its declaration.
    /// Only once its server has loaded the project (before, the answer
    /// would be short). Returns a tag; the count lands in `usage_results`.
    pub fn count_usages(&mut self, editor: WidgetId, at: (u32, u32)) -> Option<u64> {
        let doc = self.docs.get(&self.primary(editor))?;
        let server = &self.servers[doc.server];
        if !server.quiescent {
            return None;
        }
        let c = server.client.as_ref()?;
        let id = c.goto(Goto::References, &doc.uri, at);
        let tag = self.next_tag;
        self.next_tag += 1;
        self.usages_pending.push((doc.server, id, tag));
        Some(tag)
    }

    /// Count the implementations of the symbol at `at` (S19: Code
    /// Vision's "N implementations"), as [`count_usages`](Self::count_usages)
    /// counts usages; its answer lands in `usage_results` too.
    pub fn count_implementations(&mut self, editor: WidgetId, at: (u32, u32)) -> Option<u64> {
        let doc = self.docs.get(&self.primary(editor))?;
        let server = &self.servers[doc.server];
        if !server.quiescent {
            return None;
        }
        let c = server.client.as_ref()?;
        if !c.supports("implementationProvider") {
            return None;
        }
        let id = c.goto(Goto::Implementation, &doc.uri, at);
        let tag = self.next_tag;
        self.next_tag += 1;
        self.usages_pending.push((doc.server, id, tag));
        Some(tag)
    }

    /// Whether `editor`'s server can count usages now (D-481).
    pub fn counts_usages(&self, editor: WidgetId) -> bool {
        self.docs.get(&self.primary(editor)).is_some_and(|d| {
            let s = &self.servers[d.server];
            // Only a server offering references (OxIDE's Java server
            // doesn't, and refused every request, D-514).
            s.quiescent
                && s.client
                    .as_ref()
                    .is_some_and(|c| c.supports("referencesProvider"))
        })
    }

    /// How many usage counts are in flight.
    pub fn usages_in_flight(&self) -> usize {
        self.usages_pending.len()
    }

    /// Docs for char `at` in `editor` (hover, Quick Documentation); the
    /// answer lands in `hover_result`. False if no server serves it.
    pub fn hover(&mut self, tree: &mut WidgetTree, editor: WidgetId, at: usize) -> bool {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let Some(c) = &self.servers[doc.server].client else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        if let Some((s, id, ..)) = self.hover_pending.take()
            && let Some(old) = &self.servers[s].client
        {
            old.cancel(id);
        }
        let id = c.hover(&doc.uri, e.buffer.utf16_position(at));
        self.hover_pending = Some((doc.server, id, editor, e.buffer.version(), at));
        true
    }

    /// The uses of the symbol at `editor`'s caret (D-586); the answer
    /// lands in `highlight_result`, for this caret and version. A request
    /// still in flight is cancelled. False if no server serves it.
    pub fn document_highlight(&mut self, tree: &mut WidgetTree, editor: WidgetId) -> bool {
        if let Some((s, id, ..)) = self.highlight_pending.take()
            && let Some(old) = &self.servers[s].client
        {
            old.cancel(id);
        }
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let Some(c) = &self.servers[doc.server].client else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let caret = e.buffer.caret();
        let id = c.document_highlight(&doc.uri, e.buffer.utf16_position(caret));
        self.highlight_pending = Some((doc.server, id, editor, e.buffer.version(), caret));
        true
    }

    /// Does the word at char `at` in `editor` resolve (⌘-hover)? Asks
    /// for its definition; a hit lands in `probe_result`.
    pub fn probe(&mut self, tree: &mut WidgetTree, editor: WidgetId, at: usize) {
        let Some(doc) = self.docs.get(&self.primary(editor)) else {
            return;
        };
        let Some(c) = &self.servers[doc.server].client else {
            return;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        if let Some((s, id, ..)) = self.probe_pending.take()
            && let Some(old) = &self.servers[s].client
        {
            old.cancel(id);
        }
        let id = c.goto(Goto::Definition, &doc.uri, e.buffer.utf16_position(at));
        self.probe_pending = Some((doc.server, id, editor, e.buffer.version(), at));
    }

    /// Ask `via`'s server, in the background, where the symbol at `at`
    /// (line, UTF-16 column) of `uri` (any file it knows) is defined,
    /// implemented, declared or used (the gutter's hierarchy markers,
    /// D-482, D-491). Call after `sync`. Returns a tag; the answer lands in
    /// `ask_results`. `None` if no server serves `via`.
    pub fn ask_in(&mut self, via: WidgetId, kind: Goto, uri: &str, at: (u32, u32)) -> Option<u64> {
        let doc = self.docs.get(&self.primary(via))?;
        let c = self.servers[doc.server].client.as_ref()?;
        let id = c.goto(kind, uri, at);
        let tag = self.next_tag;
        self.next_tag += 1;
        self.asks_pending.push((doc.server, id, tag));
        Some(tag)
    }

    /// How many [`Self::ask_in`] requests are unanswered.
    pub fn asks_in_flight(&self) -> usize {
        self.asks_pending.len()
    }

    /// Whether `editor`'s server offers `provider` (a capability such as
    /// `implementationProvider`); false without a server.
    pub fn supports(&self, editor: WidgetId, provider: &str) -> bool {
        self.docs.get(&self.primary(editor)).is_some_and(|d| {
            self.servers[d.server]
                .client
                .as_ref()
                .is_some_and(|c| c.supports(provider))
        })
    }

    /// Cancel a request from [`Self::ask_in`] that's no longer wanted.
    pub fn cancel_ask(&mut self, tag: u64) {
        if let Some(i) = self.asks_pending.iter().position(|a| a.2 == tag) {
            let (s, id, _) = self.asks_pending.remove(i);
            if let Some(c) = &self.servers[s].client {
                c.cancel(id);
            }
        }
    }

    /// Whether `editor`'s server has loaded the project and is idle, so
    /// its answers about the whole project are complete.
    pub fn settled(&self, editor: WidgetId) -> bool {
        self.docs.get(&self.primary(editor)).is_some_and(|d| {
            let s = &self.servers[d.server];
            s.client.is_some() && s.quiescent
        })
    }

    /// Whether `editor`'s problems are in (D-652, Analyze code before a
    /// commit): its server is idle and, if it's asked for them, has
    /// answered for the text as it is. `None`: no server for the file.
    /// Whether a language server is still starting (S21: Inspect Code
    /// waits for it to take its files).
    pub fn any_starting(&self) -> bool {
        self.servers
            .iter()
            .any(|s| s.client.is_some() && s.progress.as_deref() == Some("starting"))
    }

    pub fn diagnostics_ready(&self, editor: WidgetId) -> Option<bool> {
        let d = self.docs.get(&self.primary(editor))?;
        let s = &self.servers[d.server];
        let c = s.client.as_ref()?;
        let pulls = c.supports("diagnosticProvider");
        Some(s.quiescent && d.pull.is_none() && (d.answered || !pulls))
    }

    /// Whether `editor`'s server has been sent its text as it is (no
    /// server: yes). After an edit, [`Self::diagnostics_ready`] then waits
    /// for the problems of the new text (D-719: Code Cleanup's next round).
    pub fn synced(&self, tree: &mut WidgetTree, editor: WidgetId) -> bool {
        let Some(d) = self.docs.get(&self.primary(editor)) else {
            return true;
        };
        tree.get_mut_quiet::<EditorView>(editor)
            .is_none_or(|e| e.buffer.version() == d.sent_version)
    }

    /// Tell `editor`'s server its file is saved (D-652, Analyze code): a
    /// server that checks files when they're saved (a build's warnings)
    /// checks it again. Whether there was a server to tell.
    pub fn notify_saved(&self, editor: WidgetId) -> bool {
        let Some(d) = self.docs.get(&self.primary(editor)) else {
            return false;
        };
        let mut told = false;
        for doc in std::iter::once(d).chain(&d.companions) {
            if let Some(c) = &self.servers[doc.server].client {
                c.did_save(&doc.uri);
                told = true;
            }
        }
        told
    }

    /// Ask `editor`'s server for its problems again (D-652: after the
    /// save Analyze code told it of); `diagnostics_ready` waits for the
    /// answer.
    pub fn repull_diagnostics(&mut self, editor: WidgetId) {
        let primary = self.primary(editor);
        let Some(d) = self.docs.get_mut(&primary) else {
            return;
        };
        let Some(c) = &self.servers[d.server].client else {
            return;
        };
        if !c.supports("diagnosticProvider") {
            return;
        }
        if let Some(p) = d.pull.take() {
            c.cancel(p);
        }
        d.pull = Some(c.pull_diagnostics(&d.uri, d.doc_version));
        d.answered = false;
    }

    /// Whether `editor`'s server is starting or doing work it reports
    /// (a check under way).
    pub fn server_busy(&self, editor: WidgetId) -> bool {
        self.docs.get(&self.primary(editor)).is_some_and(|d| {
            let s = &self.servers[d.server];
            s.client.is_some() && (!s.work.is_empty() || s.progress.as_deref() == Some("starting"))
        })
    }

    /// The problems a check reported for `path` (rust-analyzer's `cargo
    /// check`, any file, open or not; D-309).
    pub fn checked_of(&self, path: &Path) -> &[oxide_lsp::Diagnostic] {
        self.checked.get(path).map_or(&[], Vec::as_slice)
    }

    pub fn cancel_symbols(&mut self) {
        for (s, id) in self.symbol_requests.drain(..) {
            if let Some(c) = &self.servers[s].client {
                c.cancel(id);
            }
        }
        self.symbol_results.clear();
    }

    /// Whether any server is running (Search Everywhere's symbol tabs).
    pub fn has_servers(&self) -> bool {
        self.servers.iter().any(|s| s.client.is_some())
    }

    /// Inlay hints for the active editor's visible lines (and 100 either
    /// side), when what's shown is for older text or other lines. One
    /// request at a time per document.
    /// Ask the active editor's server what folds (D-214): once per
    /// document version, one request at a time, once it's ready.
    fn request_folds(&mut self, active: Option<WidgetId>) {
        let Some(editor) = active else { return };
        let key = self.primary(editor);
        let Some(doc) = self.docs.get_mut(&key) else {
            return;
        };
        let server = &self.servers[doc.server];
        let Some(c) = server
            .client
            .as_ref()
            .filter(|c| server.quiescent && c.supports("foldingRangeProvider"))
        else {
            return;
        };
        if doc.folds.is_some() || doc.folds_for == Some(doc.doc_version) {
            return;
        }
        doc.folds = Some(c.folding_ranges(&doc.uri, doc.doc_version));
    }

    fn request_hints(&mut self, tree: &mut WidgetTree, active: Option<WidgetId>) {
        if !self.inlay_hints {
            return;
        }
        let Some(editor) = active else { return };
        let key = self.primary(editor);
        let Some(doc) = self.docs.get_mut(&key) else {
            return;
        };
        let server = &self.servers[doc.server];
        // Not before the workspace has loaded (every type would be unknown).
        let Some(c) = server
            .client
            .as_ref()
            .filter(|c| server.ready_after.is_some() && c.supports("inlayHintProvider"))
        else {
            return;
        };
        if doc.hints.is_some() {
            return;
        }
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return;
        };
        let visible = e.visible_lines();
        let lines = e.buffer.line_count();
        // Hints asked for through the last line cover the rest: the view's
        // range ends past it (else a file that fits on screen was asked
        // again every frame; D-331).
        let fresh = doc.hints_for.is_some_and(|(v, (a, b))| {
            v == doc.doc_version
                && a as usize <= visible.start
                && (visible.end <= b as usize || b as usize + 1 >= lines)
        });
        if fresh || e.buffer.version() != doc.sent_version {
            return;
        }
        let from = visible.start.saturating_sub(100);
        let to = visible.end + 100;
        // Inside the document: the server refuses positions past its end.
        let end = if to >= lines {
            e.buffer.utf16_position(e.buffer.len_chars())
        } else {
            (to as u32, 0)
        };
        doc.hints = Some(c.inlay_hints(&doc.uri, doc.doc_version, (from as u32, 0), end));
    }

    fn tokens_all(&mut self, server: usize) {
        for doc in self.docs.values_mut().filter(|d| d.server == server) {
            doc.request_tokens(&self.servers[server]);
        }
    }

    fn handle(&mut self, tree: &mut WidgetTree, s: usize, event: LspEvent) {
        match event {
            LspEvent::Initialized {
                server,
                semantic_legend,
            } => {
                self.servers[s].name = server;
                self.servers[s].legend = semantic_legend;
                // A server that doesn't say when it's loaded is ready now
                // (D-329): what's open is checked and coloured.
                if !self.specs[self.servers[s].spec].reports_status {
                    self.project_generation += 1;
                    let server = &mut self.servers[s];
                    server.quiescent = true;
                    server.progress = None;
                    server
                        .ready_after
                        .get_or_insert(server.started.elapsed().as_secs_f32());
                    self.pull_all(s);
                    self.tokens_all(s);
                }
            }
            LspEvent::Progress {
                token,
                title,
                message,
                percentage,
                done,
            } => {
                // The command, not the long name it reports with its version.
                let name = self.specs[self.servers[s].spec].command.clone();
                let server = &mut self.servers[s];
                server.progress = None;
                let at = server.work.iter().position(|(t, _)| *t == token);
                match (at, done) {
                    (Some(i), true) => {
                        server.work.remove(i);
                        if server
                            .work_started
                            .remove(&token)
                            .is_some_and(|t| t.elapsed() >= LONG_WORK)
                        {
                            server.long_work = true;
                        }
                        // Its last task done, after a long one (an import,
                        // indexing): what it knows of the project may have
                        // changed (D-495). A quick pass (pyright analysing
                        // after each question) isn't: counting it made the
                        // markers ask, and it analyse, for ever (D-499).
                        if server.work.is_empty() && std::mem::take(&mut server.long_work) {
                            self.project_generation += 1;
                        }
                    }
                    (_, true) => {}
                    (at, false) => {
                        let task = TaskProgress {
                            title: format!("{name}: {title}"),
                            detail: message,
                            fraction: percentage.map(|p| p.min(100) as f32 / 100.0),
                        };
                        match at {
                            // A report without a message keeps the last.
                            Some(i) => {
                                let old = &mut server.work[i].1;
                                old.fraction = task.fraction.or(old.fraction);
                                if task.detail.is_some() {
                                    old.detail = task.detail;
                                }
                            }
                            None => {
                                server.work_started.insert(token.clone(), Instant::now());
                                server.work.push((token, task))
                            }
                        }
                    }
                }
            }
            LspEvent::Status { quiescent, .. } => {
                let server = &mut self.servers[s];
                let became = quiescent && !server.quiescent;
                server.quiescent = quiescent;
                if became {
                    self.project_generation += 1;
                    let server = &mut self.servers[s];
                    server.progress = None;
                    server
                        .ready_after
                        .get_or_insert(server.started.elapsed().as_secs_f32());
                    self.pull_all(s);
                    self.tokens_all(s);
                }
            }
            LspEvent::DiagnosticsRefresh => self.pull_all(s),
            LspEvent::SemanticTokensRefresh => self.tokens_all(s),
            LspEvent::FoldingRanges {
                uri,
                version,
                ranges,
                kinds,
            } => {
                let Some((&id, doc)) = self
                    .docs
                    .iter_mut()
                    .find(|(_, d)| d.server == s && d.uri == uri)
                else {
                    return;
                };
                doc.folds = None;
                // For the text on screen only (else asked again).
                if version != doc.doc_version {
                    return;
                }
                doc.folds_for = Some(version);
                let ranges: Vec<(usize, usize)> = ranges
                    .into_iter()
                    .map(|(a, b)| (a as usize, b as usize))
                    .collect();
                let views: Vec<WidgetId> = std::iter::once(id)
                    .chain(
                        self.aliases
                            .iter()
                            .filter(|(_, p)| **p == id)
                            .map(|(v, _)| *v),
                    )
                    .collect();
                // Folded by default (S21): the kinds the settings name,
                // and the file's header comment.
                let defaults: Vec<(usize, usize)> = kinds
                    .iter()
                    .filter(|(a, _, k)| self.fold_defaults.folds(k, *a == 0))
                    .map(|&(a, b, _)| (a as usize, b as usize))
                    .collect();
                for v in views {
                    if let Some(e) = tree.get_mut_quiet::<EditorView>(v) {
                        e.set_fold_ranges(ranges.clone());
                        e.fold_by_default(&defaults);
                    }
                }
            }
            LspEvent::InlayHintsRefresh => {
                for doc in self.docs.values_mut().filter(|d| d.server == s) {
                    doc.hints_for = None;
                }
            }
            LspEvent::InlayHints {
                uri,
                version,
                lines,
                hints,
            } => {
                let Some((&id, doc)) = self
                    .docs
                    .iter_mut()
                    .find(|(_, d)| d.server == s && d.uri == uri)
                else {
                    return;
                };
                doc.hints = None;
                let Some(e) = tree.get_mut_quiet::<EditorView>(id) else {
                    return;
                };
                // Only for the text on screen (else ask again next frame).
                if version != doc.doc_version || e.buffer.version() != doc.sent_version {
                    return;
                }
                doc.hints_for = Some((version, lines));
                doc.hint_edits = hints
                    .iter()
                    .filter(|h| !h.text_edits.is_empty() && h.kind != Some(2))
                    .map(|h| (h.position.line, h.label.clone(), h.text_edits.clone()))
                    .collect();
                let b = &e.buffer;
                let mut inlays = hints
                    .into_iter()
                    .map(|h| oxide_editor::Inlay {
                        at: b.char_at_utf16(h.position.line, h.position.character),
                        label: h.label,
                        // Parameter names belong to the argument after them.
                        before_next: h.kind == Some(2),
                        pad_left: h.padding_left,
                        pad_right: h.padding_right,
                    })
                    .collect::<Vec<_>>();
                // The language's own hints too (D-914).
                if let Some(path) = oxide_lsp::uri_to_path(&uri) {
                    let ext = crate::language::file_ext(&path).unwrap_or_default();
                    let finders: Vec<_> = self
                        .inlay_finders
                        .iter()
                        .filter(|f| f.extensions.contains(&ext.as_str()))
                        .map(|f| f.find)
                        .collect();
                    if !finders.is_empty() {
                        let text = b.text();
                        let root = self.project_root.clone().unwrap_or_default();
                        let rope = b.rope();
                        for f in finders {
                            for (byte, label) in f(&path, &text, &root) {
                                if byte <= text.len() {
                                    inlays.push(oxide_editor::Inlay {
                                        at: rope.byte_to_char(byte),
                                        label,
                                        before_next: false,
                                        pad_left: true,
                                        pad_right: false,
                                    });
                                }
                            }
                        }
                        inlays.sort_by_key(|i| i.at);
                    }
                }
                for r in e.set_inlays(inlays.clone()) {
                    tree.invalidate(r);
                }
                // Other views of the document (splits) show them too.
                let others: Vec<WidgetId> = self
                    .aliases
                    .iter()
                    .filter(|(_, p)| **p == id)
                    .map(|(v, _)| *v)
                    .collect();
                for v in others {
                    if let Some(e) = tree.get_mut_quiet::<EditorView>(v) {
                        for r in e.set_inlays(inlays.clone()) {
                            tree.invalidate(r);
                        }
                    }
                }
            }
            LspEvent::SemanticTokens {
                uri,
                version,
                tokens,
            } => {
                let Some((&id, doc)) = self
                    .docs
                    .iter_mut()
                    .find(|(_, d)| d.server == s && d.uri == uri)
                else {
                    return;
                };
                if version != doc.doc_version {
                    return; // for older text; a newer request follows
                }
                let Some((_, sent)) = doc.tokens.take() else {
                    return;
                };
                let Some(editor) = tree.get_mut_quiet::<EditorView>(id) else {
                    return;
                };
                if editor.buffer.version() != doc.sent_version {
                    return; // edited since; those edits ask again
                }
                let server = &mut self.servers[s];
                let (Some(legend), spec) = (&server.legend, &self.specs[server.spec]) else {
                    return;
                };
                let map = spec.semantic_capture;
                let captures = &mut server.captures;
                let rows =
                    crate::semantic::token_rows(&editor.buffer.rope(), &tokens, |ty, mods| {
                        *captures.entry((ty, mods)).or_insert_with(|| {
                            let ty = legend.types.get(ty as usize).map_or("", String::as_str);
                            let mods: Vec<&str> = legend
                                .modifiers
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| *i < 32 && mods & (1 << i) != 0)
                                .map(|(_, m)| m.as_str())
                                .collect();
                            let capture = map(ty, &mods)?;
                            let local = matches!(
                                capture,
                                "variable" | "variable.parameter" | "variable.mutable"
                            );
                            semantic_style(capture, &mods).map(|h| (h, local))
                        })
                    });
                // Semantic highlighting (S21): a local's colour from its
                // name, so each reads apart and the same name matches.
                let rope = editor.buffer.rope();
                let rainbow = self.rainbow;
                let rows: crate::semantic::Rows = rows
                    .into_iter()
                    .enumerate()
                    .map(|(row, spans)| {
                        let line = (rainbow && spans.iter().any(|(_, (_, l))| *l))
                            .then(|| rope.line(row).to_string());
                        spans
                            .into_iter()
                            .map(|(r, (mut h, local))| {
                                if local
                                    && let Some(line) = &line
                                    && let Some(name) = line.get(r.clone())
                                {
                                    h.color = Some(crate::syntax_theme::rainbow(name));
                                }
                                (r, h)
                            })
                            .collect()
                    })
                    .collect();
                // Names to import (D-601).
                let unresolved: Vec<oxide_lsp::Range> = tokens
                    .iter()
                    .filter(|t| {
                        let ty = legend.types.get(t.ty as usize).map_or("", String::as_str);
                        let mods: Vec<&str> = legend
                            .modifiers
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| *i < 32 && t.mods & (1 << i) != 0)
                            .map(|(_, m)| m.as_str())
                            .collect();
                        map(ty, &mods) == Some("error.unresolved")
                    })
                    .map(|t| oxide_lsp::Range {
                        start: oxide_lsp::Position {
                            line: t.line,
                            character: t.start,
                        },
                        end: oxide_lsp::Position {
                            line: t.line,
                            character: t.start + t.length,
                        },
                    })
                    .collect();
                self.unresolved
                    .push((id, editor.buffer.version(), unresolved));
                self.semantic.push(SemanticUpdate {
                    editor: id,
                    rows,
                    ms: sent.elapsed().as_secs_f32() * 1000.0,
                });
            }
            LspEvent::Diagnostics {
                uri,
                version,
                items,
                pulled,
            } if self.specs[self.servers[s].spec].companion.is_some() => {
                // A companion's (D-519): for the text on screen, pushed or
                // pulled; none from one that would repeat the main one's.
                if self.specs[self.servers[s].spec]
                    .companion
                    .is_some_and(|c| !c.diagnostics)
                {
                    return;
                }
                let Some((&id, doc)) = self
                    .docs
                    .iter_mut()
                    .find(|(_, d)| d.companions.iter().any(|c| c.server == s && c.uri == uri))
                else {
                    return;
                };
                let c = doc
                    .companions
                    .iter_mut()
                    .find(|c| c.server == s && c.uri == uri)
                    .expect("found");
                if version.is_some_and(|v| v != c.doc_version) {
                    return;
                }
                if pulled {
                    c.pull = None;
                }
                c.pulled = items;
                self.show_diagnostics(tree, id);
            }
            LspEvent::Diagnostics {
                uri,
                version,
                items,
                pulled,
            } => {
                // Every file's checks, for the Project scope (D-309).
                if !pulled && let Some(path) = oxide_lsp::uri_to_path(&uri) {
                    if items.is_empty() {
                        self.checked.remove(&path);
                    } else {
                        self.checked.insert(path, items.clone());
                    }
                    self.diagnostics_generation += 1;
                }
                let Some((&id, doc)) = self
                    .docs
                    .iter_mut()
                    .find(|(_, d)| d.server == s && d.uri == uri)
                else {
                    return;
                };
                if pulled {
                    if version.is_some_and(|v| v != doc.doc_version) {
                        return; // for older text
                    }
                    doc.pull = None;
                    doc.answered = true;
                    doc.pulled = items;
                } else {
                    // Results of a check, for the text as last saved: placed
                    // in that text, then mapped through the edits since.
                    let Some(e) = tree.get_mut_quiet::<EditorView>(id) else {
                        return;
                    };
                    for (m, _) in doc.checked.drain(..) {
                        e.buffer.remove_marker(m);
                    }
                    let Some((text, seq)) = e.buffer.saved_text() else {
                        return;
                    };
                    for d in items {
                        let a = char_at_utf16(&text, d.range.start);
                        let b = char_at_utf16(&text, d.range.end);
                        let (Some(a), Some(b)) =
                            (e.buffer.map_from(seq, a), e.buffer.map_from(seq, b))
                        else {
                            continue;
                        };
                        let m = e.buffer.add_marker(a..b.max(a));
                        doc.checked.push((m, d));
                    }
                }
                self.show_diagnostics(tree, id);
            }
            LspEvent::Completion { id, items, ms } => {
                let Some((server, want, editor_id, start, caret, version)) = self.pending else {
                    return;
                };
                if server != s || id != want {
                    return;
                }
                self.pending = None;
                self.completion_ms = Some(ms);
                let Some(editor) = tree.get_mut_quiet::<EditorView>(editor_id) else {
                    return;
                };
                if editor.buffer.version() != version || editor.buffer.caret() != caret {
                    return; // the user moved on; a newer request follows
                }
                let prefix: String = editor.buffer.rope().slice(start..caret).to_string();
                let (entries, selected) =
                    completion_entries(&editor.buffer, items, &prefix, start..caret);
                let language = self.specs[self.servers[s].spec].language_id.to_string();
                // A profile's completion asked for the same: it goes
                // first (D-720); held until it says whether it answers.
                if let Some((e, v, c, took)) = self.source_asked
                    && (e, v, c) == (editor_id, version, caret)
                {
                    match took {
                        // A source that adds: the server's rows, then its.
                        Some(true) if self.source_adds => {
                            let mut entries = entries;
                            if let Some((se, sv, sc, ss, theirs)) = self.source_entries.take()
                                && (se, sv, sc) == (editor_id, version, caret)
                                && ss == start
                            {
                                entries.extend(theirs);
                            }
                            self.completion.language = language;
                            self.completion
                                .present(tree, editor_id, start, entries, selected);
                            return;
                        }
                        Some(true) => return,
                        None => {
                            self.held_lookup =
                                Some((editor_id, start, entries, selected, language));
                            return;
                        }
                        Some(false) => {}
                    }
                }
                self.completion.language = language;
                self.completion
                    .present(tree, editor_id, start, entries, selected);
            }
            LspEvent::CompletionResolved {
                id,
                additional,
                detail,
                documentation,
            } => {
                // A row's type and documentation (D-1123).
                if let Some((generation, item)) = self.describing.remove(&(s, id)) {
                    // As its language reads the detail, else its first line.
                    let full = detail.clone().unwrap_or_default();
                    let row = match self.specs[self.servers[s].spec].completion_detail {
                        Some(read) => read(&full),
                        None => crate::language::CompletionRow {
                            detail: full.lines().next().unwrap_or_default().trim().to_string(),
                            ..Default::default()
                        },
                    };
                    self.completion
                        .describe(tree, generation, item, row, detail, documentation);
                    return;
                }
                let Some((server, want, editor_id, version, start)) = self.resolving else {
                    return;
                };
                if server != s || id != want || additional.is_empty() {
                    return;
                }
                self.resolving = None;
                let Some(e) = tree.get_mut_quiet::<EditorView>(editor_id) else {
                    return;
                };
                let b = &e.buffer;
                let edits: Vec<(Range<usize>, String)> = additional
                    .iter()
                    .map(|(r, t)| {
                        (
                            b.char_at_utf16(r.start.line, r.start.character)
                                ..b.char_at_utf16(r.end.line, r.end.character),
                            t.clone(),
                        )
                    })
                    .collect();
                // Positions are for the text right after accepting: fine if
                // nothing changed since, or if they're all above it.
                if b.version() == version || edits.iter().all(|(r, _)| r.end <= start) {
                    for r in e.apply_edits_keeping_caret(edits) {
                        tree.invalidate(r);
                    }
                    self.completion.edited_for_user(tree, editor_id);
                }
            }
            LspEvent::SignatureHelp { id, signatures } => {
                let Some((server, want, editor, version, caret)) = self.signature_pending else {
                    return;
                };
                if server != s || id != want {
                    return;
                }
                self.signature_pending = None;
                if tree
                    .get_mut_quiet::<EditorView>(editor)
                    .is_some_and(|e| e.buffer.version() == version && e.buffer.caret() == caret)
                {
                    self.signature_result = Some((editor, signatures));
                }
            }
            LspEvent::DocumentHighlights { id, highlights } => {
                let Some((server, want, editor, version, caret)) = self.highlight_pending else {
                    return;
                };
                if server != s || id != want {
                    return;
                }
                self.highlight_pending = None;
                if let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
                    && e.buffer.version() == version
                {
                    let b = &e.buffer;
                    let uses = highlights
                        .iter()
                        .map(|(r, write)| {
                            (
                                b.char_at_utf16(r.start.line, r.start.character)
                                    ..b.char_at_utf16(r.end.line, r.end.character),
                                *write,
                            )
                        })
                        .collect();
                    self.highlight_result = Some((editor, version, caret, uses));
                }
            }
            LspEvent::Answered { id, result }
                if self.request_pending.is_some_and(|p| (p.0, p.1) == (s, id)) =>
            {
                let (_, _, editor, version, asked) = self.request_pending.take().expect("there");
                let current = tree
                    .get_mut_quiet::<EditorView>(editor)
                    .is_some_and(|e| e.buffer.version() == version);
                self.request_result = Some((editor, asked, current.then_some(result)));
            }
            LspEvent::Answered { id, result } => {
                if let Some(i) = self.asked.iter().position(|a| *a == (s, id)) {
                    self.asked.remove(i);
                    self.answers.push((s, id, Some(result)));
                }
            }
            LspEvent::Hover {
                id,
                markdown,
                range,
            } => {
                let Some((server, want, editor, version, at)) = self.hover_pending else {
                    return;
                };
                if server != s || id != want {
                    return;
                }
                self.hover_pending = None;
                if let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
                    && e.buffer.version() == version
                {
                    let b = &e.buffer;
                    let range = range.map(|r| {
                        b.char_at_utf16(r.start.line, r.start.character)
                            ..b.char_at_utf16(r.end.line, r.end.character)
                    });
                    self.hover_result = Some((editor, at, markdown, range));
                }
            }
            LspEvent::Locations { id, locations, .. }
                if self
                    .usages_pending
                    .iter()
                    .any(|&(srv, r, _)| srv == s && r == id) =>
            {
                let i = self
                    .usages_pending
                    .iter()
                    .position(|&(srv, r, _)| srv == s && r == id)
                    .unwrap();
                let (_, _, tag) = self.usages_pending.remove(i);
                // One per place (a macro can report a place twice).
                let mut places: Vec<_> = locations
                    .iter()
                    .map(|l| (l.uri.clone(), l.range.start.line, l.range.start.character))
                    .collect();
                places.sort();
                places.dedup();
                self.usage_results.push((tag, Some(places.len())));
            }
            LspEvent::Locations { id, locations, .. }
                if self
                    .lookups_pending
                    .iter()
                    .any(|&(srv, r, _)| srv == s && r == id) =>
            {
                let i = self
                    .lookups_pending
                    .iter()
                    .position(|&(srv, r, _)| srv == s && r == id)
                    .unwrap();
                let (_, _, tag) = self.lookups_pending.remove(i);
                self.lookup_results.push((tag, locations));
            }
            LspEvent::Locations { id, locations, .. }
                if self
                    .asks_pending
                    .iter()
                    .any(|&(srv, r, _)| srv == s && r == id) =>
            {
                let i = self
                    .asks_pending
                    .iter()
                    .position(|&(srv, r, _)| srv == s && r == id)
                    .unwrap();
                let (_, _, tag) = self.asks_pending.remove(i);
                self.ask_results.push((tag, locations));
            }
            LspEvent::Locations { id, locations, .. }
                if self
                    .probe_pending
                    .is_some_and(|(srv, r, ..)| srv == s && r == id) =>
            {
                let (_, _, editor, version, at) = self.probe_pending.take().unwrap();
                if !locations.is_empty()
                    && tree
                        .get_mut_quiet::<EditorView>(editor)
                        .is_some_and(|e| e.buffer.version() == version)
                {
                    self.probe_result = Some((editor, at));
                }
            }
            LspEvent::Locations { id, locations, .. } => {
                let Some((server, want, editor, version, caret)) = self.goto_pending else {
                    return;
                };
                if server != s || id != want {
                    return;
                }
                self.goto_pending = None;
                // Only if the user is still where they asked.
                if let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
                    && e.buffer.version() == version
                    && e.buffer.caret() == caret
                {
                    self.goto_result = Some((editor, self.goto_kind, locations));
                }
            }
            LspEvent::CodeActions { id, actions }
                if self.fix_pending.is_some_and(|p| (p.0, p.1) == (s, id)) =>
            {
                let (_, _, editor, version) = self.fix_pending.take().expect("there");
                let current = tree
                    .get_mut_quiet::<EditorView>(editor)
                    .is_some_and(|e| e.buffer.version() == version);
                let actions = if current {
                    actions
                        .into_iter()
                        .filter(|a| a.disabled.is_none())
                        .map(|mut a| {
                            a.server = s;
                            a
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                self.fix_result = Some((editor, actions));
            }
            LspEvent::CodeActions { id, actions }
                if self.imports_pending.is_some_and(|p| (p.0, p.1) == (s, id)) =>
            {
                let (_, _, editor, version, title) = self.imports_pending.take().expect("there");
                let current = tree
                    .get_mut_quiet::<EditorView>(editor)
                    .is_some_and(|e| e.buffer.version() == version);
                let found = current.then(|| imports_action(actions, title)).flatten();
                self.imports_result = Some((editor, found));
            }
            LspEvent::CodeActions { id, actions }
                if self
                    .fix_all_pending
                    .as_ref()
                    .is_some_and(|f| f.asks.iter().any(|a| (a.0, a.1) == (s, id))) =>
            {
                self.fix_all_answered(s, id, actions);
            }
            LspEvent::CodeActions { id, actions } => self.actions_answered(tree, s, id, actions),
            LspEvent::ApplyEdit { edit } => self.applied_edits.push(edit),
            LspEvent::RenameAt { uri, at } => self.rename_at = Some((uri, at)),
            LspEvent::CodeActionResolved { id, action }
                if self
                    .fix_all_pending
                    .as_ref()
                    .is_some_and(|f| f.resolving.iter().any(|a| (a.0, a.1) == (s, id))) =>
            {
                self.fix_all_resolved(s, id, action);
            }
            LspEvent::CodeActionResolved { id, action }
                if self
                    .preview_resolving
                    .is_some_and(|(srv, r, _)| srv == s && r == id) =>
            {
                let (_, _, tag) = self.preview_resolving.take().unwrap();
                if let Some(mut a) = action {
                    a.server = s;
                    self.preview_resolved = Some((tag, a));
                }
            }
            LspEvent::CodeActionResolved { id, action } => {
                let Some((server, want, editor, version)) = self.action_resolving else {
                    return;
                };
                if server != s || id != want {
                    return;
                }
                self.action_resolving = None;
                if tree
                    .get_mut_quiet::<EditorView>(editor)
                    .is_some_and(|e| e.buffer.version() == version)
                {
                    self.action_resolved = action.map(|mut a| {
                        a.server = s;
                        a
                    });
                }
            }
            LspEvent::PrepareRename {
                id,
                range,
                placeholder,
            } => {
                let Some((server, want, editor, version, caret)) = self.rename_pending else {
                    return;
                };
                if server != s || id != want {
                    return;
                }
                self.rename_pending = None;
                let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                    return;
                };
                if e.buffer.version() != version || e.buffer.caret() != caret {
                    return; // moved on
                }
                let Some(r) = range else {
                    self.rename_error = Some("Can't rename this".into());
                    return;
                };
                let b = &e.buffer;
                let chars = b.char_at_utf16(r.start.line, r.start.character)
                    ..b.char_at_utf16(r.end.line, r.end.character);
                let name = placeholder.unwrap_or_else(|| b.rope().slice(chars.clone()).to_string());
                self.rename_target = Some(RenameTarget {
                    editor,
                    range: chars,
                    at: (r.start.line, r.start.character),
                    name,
                });
            }
            LspEvent::Formatted { id, edits }
                if self
                    .template_formatting
                    .is_some_and(|f| (f.0, f.1) == (s, id)) =>
            {
                let (_, _, editor, version) = self.template_formatting.take().expect("there");
                if tree
                    .get_mut_quiet::<EditorView>(editor)
                    .is_some_and(|e| e.buffer.version() == version)
                {
                    self.template_format_result = Some((editor, edits));
                }
            }
            LspEvent::Formatted { id, edits }
                if self.save_formatting.is_some_and(|f| (f.0, f.1) == (s, id)) =>
            {
                let (_, _, editor, version) = self.save_formatting.take().expect("there");
                let lines = tree
                    .get_mut_quiet::<EditorView>(editor)
                    .filter(|e| e.buffer.version() == version)
                    .map(|e| {
                        e.buffer
                            .text()
                            .lines()
                            .map(str::to_string)
                            .collect::<Vec<_>>()
                    });
                let edits = lines.map(|l| keep_formatter_off(&l, edits));
                self.save_format_result = Some((editor, edits));
            }
            LspEvent::Formatted { id, edits } => {
                let Some((server, want, editor, version, _)) = self.formatting else {
                    return;
                };
                if server != s || id != want {
                    return;
                }
                self.formatting = None;
                if tree
                    .get_mut_quiet::<EditorView>(editor)
                    .is_none_or(|e| e.buffer.version() != version)
                {
                    self.format_error = Some("The file changed; reformat again".into());
                    return;
                }
                let lines: Vec<String> = tree
                    .get_mut_quiet::<EditorView>(editor)
                    .map(|e| e.buffer.text().lines().map(str::to_string).collect())
                    .unwrap_or_default();
                self.format_result = Some((editor, keep_formatter_off(&lines, edits)));
            }
            LspEvent::WillRenameFiles { id, edit } => {
                if let Some(i) = self.will_rename_pending.iter().position(|&p| p == (s, id)) {
                    self.will_rename_pending.remove(i);
                    self.will_rename_results.push((s, id, edit));
                }
            }
            LspEvent::Renamed { id, edit } => {
                let Some((server, want, editor, version)) = self.renaming else {
                    return;
                };
                if server != s || id != want {
                    return;
                }
                self.renaming = None;
                if tree
                    .get_mut_quiet::<EditorView>(editor)
                    .is_none_or(|e| e.buffer.version() != version)
                {
                    self.rename_error = Some("The file changed; rename again".into());
                    return;
                }
                match edit {
                    Some(edit) => self.rename_edit = Some(edit),
                    None => self.rename_error = Some("Nothing to rename".into()),
                }
            }
            LspEvent::WorkspaceSymbols { id, symbols, .. } => {
                if let Some(i) = self
                    .symbol_requests
                    .iter()
                    .position(|&(srv, r)| srv == s && r == id)
                {
                    self.symbol_requests.remove(i);
                    self.symbol_results.push((s, id, symbols));
                }
            }
            LspEvent::RequestFailed { id, .. }
                if self
                    .usages_pending
                    .iter()
                    .any(|&(srv, r, _)| srv == s && r == id) =>
            {
                let i = self
                    .usages_pending
                    .iter()
                    .position(|&(srv, r, _)| srv == s && r == id)
                    .unwrap();
                let (_, _, tag) = self.usages_pending.remove(i);
                self.usage_results.push((tag, None));
            }
            // Saving's and Optimize Imports' asks (D-593): answered with
            // nothing.
            LspEvent::RequestFailed { id, .. }
                if self.request_pending.is_some_and(|p| (p.0, p.1) == (s, id)) =>
            {
                let (_, _, editor, _, asked) = self.request_pending.take().expect("there");
                self.request_result = Some((editor, asked, None));
            }
            LspEvent::RequestFailed { id, message } if self.asked.contains(&(s, id)) => {
                self.asked.retain(|a| *a != (s, id));
                self.answers.push((s, id, None));
                // Why, for an agent's tool (D-692); the last few kept.
                self.answer_errors.push(((s, id), message));
                if self.answer_errors.len() > 32 {
                    self.answer_errors.remove(0);
                }
            }
            LspEvent::RequestFailed { id, .. }
                if self
                    .template_formatting
                    .is_some_and(|f| (f.0, f.1) == (s, id)) =>
            {
                self.template_formatting = None;
            }
            LspEvent::RequestFailed { id, .. }
                if self.fix_pending.is_some_and(|p| (p.0, p.1) == (s, id)) =>
            {
                if let Some((_, _, editor, _)) = self.fix_pending.take() {
                    self.fix_result = Some((editor, Vec::new()));
                }
            }
            LspEvent::RequestFailed { id, .. }
                if self.save_formatting.is_some_and(|f| (f.0, f.1) == (s, id))
                    || self.imports_pending.is_some_and(|p| (p.0, p.1) == (s, id)) =>
            {
                if let Some((_, _, editor, _)) =
                    self.save_formatting.take_if(|f| (f.0, f.1) == (s, id))
                {
                    self.save_format_result = Some((editor, None));
                }
                if let Some((_, _, editor, _, _)) =
                    self.imports_pending.take_if(|p| (p.0, p.1) == (s, id))
                {
                    self.imports_result = Some((editor, None));
                }
            }
            LspEvent::RequestFailed { id, message } => {
                if let Some(i) = self.asks_pending.iter().position(|a| (a.0, a.1) == (s, id)) {
                    let (_, _, tag) = self.asks_pending.remove(i);
                    self.ask_results.push((tag, Vec::new()));
                }
                // A file rename's edits (D-248): none, then.
                if let Some(i) = self.will_rename_pending.iter().position(|&p| p == (s, id)) {
                    self.will_rename_pending.remove(i);
                    self.will_rename_results.push((s, id, None));
                }
                // Rename refused: say why (e.g. "No references found at
                // position", an invalid name).
                let ours = |p: Option<(usize, RequestId)>| p == Some((s, id));
                if ours(self.rename_pending.map(|p| (p.0, p.1))) {
                    self.rename_pending = None;
                    self.rename_error = Some(format!("Can't rename this: {message}"));
                }
                if let Some((srv, r, editor, version, range)) = self.formatting
                    && srv == s
                    && r == id
                {
                    self.formatting = None;
                    // A server that can't format a selection (rust-analyzer
                    // without nightly rustfmt's range support): the whole
                    // file, as IntelliJ falls back to.
                    let doc = self.docs.get(&self.primary(editor));
                    match (range, doc, &self.servers[s].client) {
                        (true, Some(doc), Some(c)) => {
                            let id = c.formatting(&doc.uri, None);
                            self.formatting = Some((s, id, editor, version, false));
                        }
                        _ => self.format_error = Some(format!("Can't reformat: {message}")),
                    }
                }
                if ours(self.renaming.map(|p| (p.0, p.1))) {
                    self.renaming = None;
                    self.rename_error = Some(format!("Can't rename: {message}"));
                }
                if self
                    .goto_pending
                    .is_some_and(|(srv, r, ..)| srv == s && r == id)
                {
                    self.goto_pending = None;
                    self.goto_result = None;
                }
                // A failed request: as if that server had no actions (or
                // the fix couldn't be resolved).
                self.fix_all_answered(s, id, Vec::new());
                self.fix_all_resolved(s, id, None);
                let asked = |a: &Option<ActionsAsk>| a.as_ref().is_some_and(|a| a.is(s, id));
                if asked(&self.actions_pending) || asked(&self.bulb_pending) {
                    self.actions_answered(tree, s, id, Vec::new());
                }
                if let Some(i) = self.commands_pending.iter().position(|&c| c == (s, id)) {
                    self.commands_pending.remove(i);
                    self.command_error = Some(message.clone());
                }
                if self
                    .action_resolving
                    .is_some_and(|(srv, r, ..)| srv == s && r == id)
                {
                    self.action_resolving = None;
                }
                // A server that can't answer (no `workspace/symbol`)
                // answers nothing: Search Everywhere stops waiting on it
                // (D-904; it said "Searching…" for good).
                if let Some(i) = self
                    .symbol_requests
                    .iter()
                    .position(|&(srv, r)| srv == s && r == id)
                {
                    self.symbol_requests.remove(i);
                    self.symbol_results.push((s, id, Vec::new()));
                }
                for doc in self.docs.values_mut() {
                    if doc.pull == Some(id) {
                        doc.pull = None;
                        doc.answered = true;
                    }
                    if doc.hints == Some(id) {
                        doc.hints = None;
                    }
                    if doc.tokens.is_some_and(|(t, _)| t == id) {
                        doc.tokens = None;
                    }
                }
            }
            LspEvent::Exited => {
                // Exited after refusing to start: keep why.
                let refused = self.servers[s]
                    .progress
                    .as_deref()
                    .is_some_and(|p| p.starts_with("failed: "));
                // Stopped by itself while working (out of memory, a crash,
                // S25): started again, a few times.
                let server = &mut self.servers[s];
                if !refused
                    && let Some(w) = self.waker.clone()
                    && restart_after_crash(&mut server.crashes, Instant::now())
                {
                    let name = server.name.clone();
                    server
                        .log
                        .error("It stopped unexpectedly: starting it again");
                    self.server_notices.push((
                        s,
                        format!(
                            "{name} stopped unexpectedly: it was started again{}",
                            last_words(&server.log)
                        ),
                    ));
                    self.restart(s, &w);
                    // The new one's crash history goes on.
                    return;
                }
                if !refused {
                    let name = server.name.clone();
                    if server.crashes.len() >= MAX_CRASHES {
                        // A companion's own advice first (D-1070), else
                        // only how to restart it.
                        let advice = self.specs[server.spec]
                            .companion
                            .and_then(|c| c.when_stopping);
                        server.log.error(&format!(
                            "It stopped {MAX_CRASHES} times in {} minutes: not started again",
                            CRASH_WINDOW.as_secs() / 60
                        ));
                        self.server_notices.push((s, keeps_stopping(&name, advice)));
                    } else if !server.stopped {
                        server.log.error("It stopped unexpectedly");
                        self.server_notices.push((
                            s,
                            format!("{name} stopped unexpectedly{}", last_words(&server.log)),
                        ));
                    }
                    server.progress = Some("exited".into());
                }
                self.servers[s].work.clear();
            }
            // What it wants the user to see (D-1120): errors and warnings
            // as notices, with its log a click away; the rest is logged.
            LspEvent::Message { level, text } => {
                if level <= 2 && !text.trim().is_empty() {
                    let name = self.servers[s].name.clone();
                    self.server_notices
                        .push((s, format!("{name}: {}", text.trim())));
                }
            }
            // It refused to start (D-370): failed, saying why, not
            // "Starting…" for ever.
            LspEvent::InitializeFailed { message } => {
                self.servers[s]
                    .log
                    .error(&format!("It refused to start: {message}"));
                self.servers[s].progress = Some(format!("failed: {message}"));
                self.servers[s].work.clear();
            }
        }
    }

    /// Servers' work under way, for the background tasks indicator
    /// (D-118): starting, then each work-done progress.
    pub fn tasks(&self) -> Vec<TaskProgress> {
        let mut out = Vec::new();
        for s in &self.servers {
            if s.client.is_some() && s.progress.as_deref() == Some("starting") {
                out.push(TaskProgress {
                    title: format!("Starting {}", s.name),
                    detail: None,
                    fraction: None,
                });
            }
            out.extend(s.work.iter().map(|(_, t)| t.clone()));
        }
        out
    }

    /// Every server and how it's doing (D-123).
    pub fn servers(&self) -> Vec<ServerInfo> {
        self.servers
            .iter()
            .map(|s| {
                let (state, detail) = match (&s.client, s.progress.as_deref()) {
                    (None, _) if s.stopped => (ServerState::Stopped, "Stopped".into()),
                    // Declined (a download, a plugin's server): the user's
                    // choice, not a fault.
                    (None, Some("not allowed")) => (ServerState::Stopped, "Not allowed".into()),
                    (None, p) => (ServerState::Failed, p.unwrap_or("Not running").to_string()),
                    (_, Some("exited")) => (ServerState::Failed, "Exited".into()),
                    (_, Some(p)) if p.starts_with("failed: ") => {
                        (ServerState::Failed, p["failed: ".len()..].to_string())
                    }
                    (_, Some("starting")) => (ServerState::Starting, "Starting…".into()),
                    _ if !s.work.is_empty() => {
                        let t = &s.work[0].1;
                        // Its title without the server's name before it.
                        let title = t
                            .title
                            .split_once(": ")
                            .map_or(t.title.as_str(), |(_, r)| r);
                        let detail = match &t.detail {
                            Some(d) => format!("{title} {d}"),
                            None => title.to_string(),
                        };
                        (ServerState::Working, detail)
                    }
                    _ if s.quiescent => (
                        ServerState::Ready,
                        match s.ready_after {
                            Some(t) => format!("Ready (loaded in {t:.1} s)"),
                            None => "Ready".into(),
                        },
                    ),
                    _ => (ServerState::Working, "Working…".into()),
                };
                let spec = &self.specs[s.spec];
                let recent = s
                    .crashes
                    .iter()
                    .filter(|t| t.elapsed() < CRASH_WINDOW)
                    .count();
                let problem = match state {
                    ServerState::Failed => Some(format!("{}: {detail}", s.name)),
                    _ if recent > 0 => Some(format!(
                        "{} stopped unexpectedly {} in the last {} minutes",
                        s.name,
                        if recent == 1 {
                            "once".to_string()
                        } else {
                            format!("{recent} times")
                        },
                        CRASH_WINDOW.as_secs() / 60
                    )),
                    _ => None,
                };
                ServerInfo {
                    name: s.name.clone(),
                    root: s.root.clone(),
                    state,
                    detail,
                    command: spec.command.clone(),
                    language: spec.language_id,
                    extensions: spec.extensions.clone(),
                    icon: spec.icon,
                    problem,
                    log: s.log.clone(),
                }
            })
            .collect()
    }

    /// Server `i`'s process id, while it runs as a process of its own.
    pub fn server_pid(&self, i: usize) -> Option<u32> {
        self.servers.get(i)?.client.as_ref()?.pid()
    }

    /// Stop server `i` (Language Services' Stop, D-1120): shut down on a
    /// thread, not started again until Restart. Its documents wait.
    pub fn stop(&mut self, i: usize) {
        let Some(server) = self.servers.get_mut(i) else {
            return;
        };
        server.stopped = true;
        server
            .log
            .push(oxide_lsp::LogKind::Ide, "Stopped from Language Services");
        if let Some(old) = server.client.take() {
            let _ = std::thread::Builder::new()
                .name("lsp-shutdown".into())
                .spawn(move || drop(old));
        }
        server.progress = Some("stopped".into());
        server.work.clear();
        server.quiescent = false;
        server.legend = None;
        server.captures.clear();
        self.forget_requests(i);
    }

    /// New server specs (settings changed them, D-160): servers whose
    /// command, settings or initialization options changed restart with
    /// the new ones (a server read only at start: D-1071).
    pub fn reconfigure(&mut self, specs: Vec<LanguageServer>, waker: Option<&Waker>) {
        let changed: Vec<usize> = (0..self.specs.len().min(specs.len()))
            .filter(|&i| {
                self.specs[i].command != specs[i].command
                    || self.specs[i].settings != specs[i].settings
                    || self.specs[i].init_options != specs[i].init_options
            })
            .collect();
        self.specs = specs;
        let Some(w) = waker else { return };
        let restart: Vec<usize> = self
            .servers
            .iter()
            .enumerate()
            .filter(|(_, s)| changed.contains(&s.spec))
            .map(|(i, _)| i)
            .collect();
        for i in restart {
            self.restart(i, w);
        }
    }

    /// Stop server `i` and start it again (D-123): its documents are
    /// opened on the new one by the next `sync`, and requests to the old
    /// one are forgotten. The old process is shut down on a thread (that
    /// waits for it to exit), never on the UI thread.
    /// Start again every server whose program `command` wasn't found
    /// (just installed from Settings ▸ Components, D-570).
    pub fn restart_missing(&mut self, command: &str, waker: &Waker) {
        let missing: Vec<usize> = (0..self.servers.len())
            .filter(|&i| {
                self.servers[i].client.is_none()
                    && self.specs[self.servers[i].spec].command == command
            })
            .collect();
        for i in missing {
            self.restart(i, waker);
        }
    }

    pub fn restart(&mut self, i: usize, waker: &Waker) {
        let Some(server) = self.servers.get_mut(i) else {
            return;
        };
        if let Some(old) = server.client.take() {
            let _ = std::thread::Builder::new()
                .name("lsp-shutdown".into())
                .spawn(move || drop(old));
        }
        let spec = &self.specs[server.spec];
        let w = waker.clone();
        let init = crate::language::init_options_at(spec, &server.root);
        server.stopped = false;
        server.client = match &init {
            Ok(init) => LspClient::spawn_logged(
                &with_env(
                    &self.env,
                    crate::language::server_command(spec, &server.root),
                ),
                &server.root,
                crate::language::settings_at(spec, &server.root),
                init.clone(),
                server.log.clone(),
                move || w.wake(),
            )
            .ok()
            .inspect(|c| crate::language::send_on_start(spec, c, &server.root)),
            Err(_) => None,
        };
        server.name = program_name(&spec.command);
        server.progress = Some(match (&server.client, &init) {
            (Some(_), _) => "starting".into(),
            (None, Err(why)) => why.clone(),
            (None, Ok(_)) => format!("{} not found", spec.command),
        });
        if server.client.is_none()
            && let Some(why) = &server.progress
        {
            server.log.error(&format!("Not started: {why}"));
        }
        server.work.clear();
        server.quiescent = false;
        server.started = Instant::now();
        server.ready_after = None;
        server.legend = None;
        server.captures.clear();
        self.watch_start();
        self.forget_requests(i);
    }

    /// Forget what server `i` had (its documents, opened on it again by
    /// `sync`) and was asked (answered with nothing): it was restarted or
    /// stopped.
    fn forget_requests(&mut self, i: usize) {
        self.docs.retain(|_, d| d.server != i);
        // Documents it had as a companion: opened on it again by `sync`.
        for d in self.docs.values_mut() {
            if d.companions.iter().any(|c| c.server == i) {
                d.companions.retain(|c| c.server != i);
                d.companions_found = false;
            }
        }
        for p in [&mut self.actions_pending, &mut self.bulb_pending] {
            if p.as_ref()
                .is_some_and(|a| a.asks.iter().any(|(s, _)| *s == i))
            {
                *p = None;
            }
        }
        self.commands_pending.retain(|(s, _)| *s != i);
        let mine =
            |p: &Option<(usize, RequestId, WidgetId, u64, usize)>| p.is_some_and(|(s, ..)| s == i);
        if self.pending.is_some_and(|(s, ..)| s == i) {
            self.pending = None;
        }
        if mine(&self.resolving) {
            self.resolving = None;
        }
        self.describing.retain(|(s, _), _| *s != i);
        for p in [
            &mut self.goto_pending,
            &mut self.probe_pending,
            &mut self.signature_pending,
            &mut self.hover_pending,
            &mut self.highlight_pending,
            &mut self.rename_pending,
        ] {
            if p.is_some_and(|(s, ..)| s == i) {
                *p = None;
            }
        }
        if self.action_resolving.is_some_and(|(s, ..)| s == i) {
            self.action_resolving = None;
        }
        if let Some((_, _, editor, _, asked)) = self.request_pending.take_if(|p| p.0 == i) {
            self.request_result = Some((editor, asked, None));
        }
        for (_, id) in self.asked.extract_if(.., |a| a.0 == i) {
            self.answers.push((i, id, None));
        }
        self.template_formatting.take_if(|f| f.0 == i);
        // Saving's and Optimize Imports' asks (D-593): answered with nothing.
        if let Some((_, _, editor, _)) = self.save_formatting.take_if(|f| f.0 == i) {
            self.save_format_result = Some((editor, None));
        }
        if let Some((_, _, editor, _, _)) = self.imports_pending.take_if(|p| p.0 == i) {
            self.imports_result = Some((editor, None));
        }
        if self.renaming.is_some_and(|(s, ..)| s == i) {
            self.renaming = None;
        }
        if self.formatting.is_some_and(|(s, ..)| s == i) {
            self.formatting = None;
        }
        self.symbol_requests.retain(|(s, _)| *s != i);
        self.lookups_pending.retain(|(s, ..)| *s != i);
    }

    /// The editor's document's problems: its language server's and
    /// inspections' (a file no server has: inspections' alone).
    pub fn diagnostics_of(&self, editor: WidgetId) -> &[oxide_lsp::Diagnostic] {
        let primary = self.primary(editor);
        match self.docs.get(&primary) {
            Some(d) => &d.diagnostics,
            None => self.inspected.get(&primary).map_or(&[], Vec::as_slice),
        }
    }

    /// Inspections found `found` in the editor's document (D-380): shown
    /// with its other problems.
    pub fn set_inspected(
        &mut self,
        tree: &mut WidgetTree,
        id: WidgetId,
        found: Vec<oxide_lsp::Diagnostic>,
    ) {
        self.set_local(tree, id, "inspections", found);
    }

    /// `source` (not a server: inspections, a shader's compiler) found
    /// `found` in the editor's document: shown with its other problems,
    /// replacing what that source found before (D-555).
    pub fn set_local(
        &mut self,
        tree: &mut WidgetTree,
        id: WidgetId,
        source: &'static str,
        found: Vec<oxide_lsp::Diagnostic>,
    ) {
        let sources = self.local.entry(id).or_default();
        match sources.iter_mut().find(|(s, _)| *s == source) {
            Some(e) => e.1 = found,
            None => sources.push((source, found)),
        }
        let merged: Vec<oxide_lsp::Diagnostic> = sources
            .iter()
            .flat_map(|(_, f)| f.iter().cloned())
            .collect();
        self.inspected.insert(id, merged);
        if self.docs.contains_key(&id) {
            self.show_diagnostics(tree, id);
            return;
        }
        self.diagnostics_generation += 1;
        let Some(editor) = tree.get_mut_quiet::<EditorView>(id) else {
            return;
        };
        let rope = editor.buffer.rope().clone();
        let path = editor.path.clone().unwrap_or_default();
        let later = self.resuppress_later(&path);
        let (kept, converted) = resolve(
            &self.resolver,
            &path,
            &rope,
            self.inspected[&id].clone(),
            later,
        );
        self.inspected.insert(id, kept);
        let views: Vec<WidgetId> = std::iter::once(id)
            .chain(
                self.aliases
                    .iter()
                    .filter(|(_, p)| **p == id)
                    .map(|(v, _)| *v),
            )
            .collect();
        for v in views {
            if let Some(e) = tree.get_mut_quiet::<EditorView>(v) {
                for r in e.set_diagnostics(converted.clone()) {
                    tree.invalidate(r);
                }
            }
        }
    }

    /// A document's problems before the inspection profile has its say
    /// (D-710): its servers' (pulled, and checked on save at their
    /// current places, without duplicates) and OxIDE's own inspections'.
    fn raw_of(&self, tree: &mut WidgetTree, id: WidgetId) -> Option<Vec<oxide_lsp::Diagnostic>> {
        let doc = self.docs.get(&id)?;
        let editor = tree.get_mut_quiet::<EditorView>(id)?;
        let mut all = doc.pulled.clone();
        for c in &doc.companions {
            all.extend(c.pulled.iter().cloned());
        }
        if let Some(sources) = self.local.get(&id) {
            all.extend(sources.iter().flat_map(|(_, f)| f.iter().cloned()));
        }
        // Without duplicates: by range and message (hashed, not copied).
        let key = |d: &oxide_lsp::Diagnostic| {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            d.message.hash(&mut h);
            let r = &d.range;
            (
                r.start.line,
                r.start.character,
                r.end.line,
                r.end.character,
                h.finish(),
            )
        };
        let mut shown: std::collections::HashSet<_> = all.iter().map(key).collect();
        for (m, d) in &doc.checked {
            let Some(r) = editor.buffer.marker(*m) else {
                continue;
            };
            let (a, b) = (
                editor.buffer.utf16_position(r.start),
                editor.buffer.utf16_position(r.end),
            );
            let mut d = d.clone();
            d.range.start = oxide_lsp::Position {
                line: a.0,
                character: a.1,
            };
            d.range.end = oxide_lsp::Position {
                line: b.0,
                character: b.1,
            };
            if shown.insert(key(&d)) {
                all.push(d);
            }
        }
        Some(all)
    }

    /// The editor's document's problems before the profile's say (D-712:
    /// Inspect Code with another profile; Code Cleanup).
    pub fn raw_diagnostics_of(
        &self,
        tree: &mut WidgetTree,
        editor: WidgetId,
    ) -> Vec<oxide_lsp::Diagnostic> {
        let primary = self.primary(editor);
        self.raw_of(tree, primary).unwrap_or_else(|| {
            self.local
                .get(&primary)
                .map(|s| s.iter().flat_map(|(_, f)| f.iter().cloned()).collect())
                .unwrap_or_default()
        })
    }

    /// The extensions some language server serves (D-712: the files
    /// Inspect Code takes).
    pub fn served_extensions(&self) -> Vec<String> {
        self.specs
            .iter()
            .flat_map(|s| s.extensions.iter().map(|e| e.to_string()))
            .collect()
    }

    /// Every document's problems shown again (D-710): the inspection
    /// profile changed.
    pub fn reresolve(&mut self, tree: &mut WidgetTree) {
        let docs: Vec<WidgetId> = self.docs.keys().copied().collect();
        for id in docs {
            self.show_diagnostics(tree, id);
        }
        let local: Vec<(WidgetId, &'static str, Vec<oxide_lsp::Diagnostic>)> = self
            .local
            .iter()
            .filter_map(|(id, s)| s.first().map(|(n, f)| (*id, *n, f.clone())))
            .collect();
        for (id, source, found) in local {
            self.set_local(tree, id, source, found);
        }
    }

    /// How many problems a document shows (its squiggles).
    pub fn problems(tree: &mut WidgetTree, editor: WidgetId) -> usize {
        tree.get_mut_quiet::<EditorView>(editor)
            .map_or(0, |e| e.diagnostics().len())
    }
}

/// Per row of `rope`, the byte ranges of `diagnostics` tagged unnecessary
/// (unused, inactive: faded) or deprecated (struck through), D-598.
pub fn mark_rows(
    rope: &oxide_syntax::Rope,
    diagnostics: &[oxide_lsp::Diagnostic],
) -> crate::semantic::Rows {
    use crate::syntax_theme::capture_style;
    let lines = rope.len_lines();
    let mut out: crate::semantic::Rows = vec![Vec::new(); lines];
    let unused = capture_style("diagnostic.unnecessary");
    let deprecated = capture_style("diagnostic.deprecated");
    // A position as (line, byte in the line).
    let at = |p: &oxide_lsp::Position| -> (usize, usize) {
        let line = (p.line as usize).min(lines.saturating_sub(1));
        let start = rope.line_to_char(line);
        let u = rope.char_to_utf16_cu(start) + p.character as usize;
        let end = rope.line_to_char(line + 1).min(rope.len_chars());
        let ch = rope
            .utf16_cu_to_char(u.min(rope.len_utf16_cu()))
            .clamp(start, end);
        (line, rope.char_to_byte(ch) - rope.line_to_byte(line))
    };
    for d in diagnostics {
        let style = match (d.unnecessary, d.deprecated) {
            (true, _) => unused,
            (false, true) => deprecated,
            _ => continue,
        };
        let Some(style) = style else { continue };
        let (a, b) = (at(&d.range.start), at(&d.range.end));
        let last = b.0.max(a.0);
        for (line, row) in out.iter_mut().enumerate().take(last + 1).skip(a.0) {
            // To the text's end, not over the line break.
            let text = rope.line(line);
            let n = text.len_chars();
            let breaks = (0..n)
                .rev()
                .take_while(|&i| matches!(text.char(i), '\n' | '\r'))
                .count();
            let len = text.len_bytes() - breaks;
            let from = if line == a.0 { a.1 } else { 0 };
            let to = if line == b.0 { b.1 } else { len };
            let (from, to) = (from.min(len), to.min(len));
            if from < to {
                row.push((from..to, style));
            }
        }
    }
    for row in &mut out {
        row.sort_by_key(|(r, _)| r.start);
    }
    out
}

#[cfg(test)]
mod tests {
    /// Completion as you type, or not (D-590).
    /// Unused or inactive code is faded and deprecated struck through,
    /// row by row in bytes, across lines (D-598); other problems aren't.
    #[test]
    fn unused_and_deprecated_code_become_rows() {
        let rope = oxide_syntax::Rope::from_str("fn a() {}\n#[cfg(x)]\nfn é() {\n}\nold();\n");
        let p = |line, character| oxide_lsp::Position { line, character };
        let d = |a: oxide_lsp::Position, b: oxide_lsp::Position, unnecessary, deprecated| {
            oxide_lsp::Diagnostic {
                range: oxide_lsp::Range { start: a, end: b },
                severity: oxide_lsp::Severity::Hint,
                message: String::new(),
                code: None,
                source: None,
                data: None,
                unnecessary,
                deprecated,
                href: None,
                related: Vec::new(),
            }
        };
        let rows = mark_rows(
            &rope,
            &[
                d(p(1, 0), p(3, 1), true, false),
                d(p(4, 0), p(4, 3), false, true),
                d(p(0, 0), p(0, 2), false, false),
            ],
        );
        let unused = crate::syntax_theme::capture_style("diagnostic.unnecessary").unwrap();
        let deprecated = crate::syntax_theme::capture_style("diagnostic.deprecated").unwrap();
        assert!(rows[0].is_empty());
        assert_eq!(rows[1], [(0..9, unused)], "to the text's end");
        assert_eq!(rows[2], [(0..9, unused)], "é is two bytes");
        assert_eq!(rows[3], [(0..1, unused)]);
        assert_eq!(rows[4], [(0..3, deprecated)]);
        assert!(deprecated.strikethrough && unused.color.is_some());
    }

    #[test]
    fn completion_as_you_type_or_only_on_request() {
        assert_eq!(wants_completion(Some(true), false, true, false), Some(true));
        assert_eq!(
            wants_completion(Some(true), false, false, false),
            Some(false),
            "off: no popup"
        );
        assert_eq!(
            wants_completion(Some(true), false, false, true),
            Some(true),
            "open: narrowed"
        );
        assert_eq!(
            wants_completion(None, true, false, false),
            Some(true),
            "⌃Space"
        );
        assert_eq!(wants_completion(None, false, true, true), None);
    }

    use super::*;

    /// A server that keeps stopping (D-1070): its companion's advice, or
    /// how to restart it.
    #[test]
    fn a_server_that_keeps_stopping_says_what_to_do() {
        assert_eq!(
            keeps_stopping("srv", Some("Give it more memory")),
            "srv keeps stopping. Give it more memory"
        );
        assert!(keeps_stopping("srv", None).starts_with("srv keeps stopping: restart it"));
        let c = crate::language::Companion::plain(false);
        assert!(!c.on_demand && c.when_stopping.is_none());
        let c = c.on_demand().when_stopping("advice");
        assert!(c.on_demand && !c.diagnostics);
        assert_eq!(c.when_stopping, Some("advice"));
    }

    /// Formatter markers (S19): with them on, edits touching lines from
    /// `@formatter:off` to `@formatter:on` (or the end) are dropped.
    #[test]
    fn formatter_markers_keep_regions() {
        let lines: Vec<String> = [
            "a",
            "// @formatter:off",
            "b",
            "// @formatter:on",
            "c",
            "// @formatter:off",
            "d",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let at = |l: u32| {
            let p = |c| oxide_lsp::Position {
                line: l,
                character: c,
            };
            (
                oxide_lsp::Range {
                    start: p(0),
                    end: p(1),
                },
                "x".to_string(),
            )
        };
        let edits = vec![at(0), at(2), at(4), at(6)];
        set_formatter_markers(true);
        let kept: Vec<u32> = keep_formatter_off(&lines, edits.clone())
            .iter()
            .map(|(r, _)| r.start.line)
            .collect();
        assert_eq!(kept, [0, 4]);
        set_formatter_markers(false);
        assert_eq!(keep_formatter_off(&lines, edits).len(), 4);
    }

    /// Code actions from a document's servers (D-519): merged once all
    /// have answered, the main server's first, each title once, each
    /// tagged with the server that offered it.
    #[test]
    fn several_servers_actions_merge() {
        let action = |title: &str| CodeAction {
            title: title.into(),
            kind: None,
            preferred: false,
            disabled: None,
            edit: None,
            raw: serde_json::Value::Null,
            server: 0,
        };
        let mut ask = ActionsAsk {
            asks: vec![(3, 10), (5, 11)],
            got: Vec::new(),
            editor: {
                let mut tree = WidgetTree::new();
                tree.add(oxide_ui::kit::widgets::Panel::new(
                    oxide_ui::kit::taffy::Style::default(),
                ))
            },
            version: 1,
            caret: 0,
        };
        assert!(!ask.answer(3, 99, Vec::new()), "not asked");
        assert!(ask.answer(5, 11, vec![action("Extract"), action("Add import")]));
        assert!(!ask.asks.is_empty());
        assert!(ask.answer(3, 10, vec![action("Add import"), action("Fix")]));
        assert!(ask.asks.is_empty());
        let all = ask.merged(&[3, 5]);
        let got: Vec<(&str, usize)> = all.iter().map(|a| (a.title.as_str(), a.server)).collect();
        assert_eq!(got, [("Add import", 3), ("Fix", 3), ("Extract", 5)]);
    }

    #[test]
    fn an_underline_spans_its_range_in_utf16_columns() {
        let rope = ropey::Rope::from_str("let é = \"😀x\";\nnext\n");
        let r = |a: (u32, u32), b: (u32, u32)| oxide_lsp::Range {
            start: oxide_lsp::Position {
                line: a.0,
                character: a.1,
            },
            end: oxide_lsp::Position {
                line: b.0,
                character: b.1,
            },
        };
        // `é` is one UTF-16 unit and two bytes.
        assert_eq!(underline(&rope, &r((0, 4), (0, 5))), (0, 4, 6));
        // The emoji is two units and four bytes: `x` is at unit 11.
        assert_eq!(underline(&rope, &r((0, 11), (0, 12))), (0, 14, 15));
        // Ending on a later line: to this line's end.
        assert_eq!(underline(&rope, &r((0, 4), (1, 2))), (0, 4, 17));
        // Empty: one character.
        assert_eq!(underline(&rope, &r((0, 4), (0, 4))), (0, 4, 6));
        // At the line's end: its line ending.
        assert_eq!(underline(&rope, &r((0, 99), (0, 99))), (0, 17, 18));
        // Past the last line: the last one.
        assert_eq!(underline(&rope, &r((9, 0), (9, 1))).0, 2);
    }

    #[test]
    fn only_the_latest_diagnostics_for_a_file_are_handled() {
        let d = |uri: &str, version: i64, pulled: bool| LspEvent::Diagnostics {
            uri: uri.into(),
            version: Some(version),
            items: Vec::new(),
            pulled,
        };
        let kept = latest_diagnostics(vec![
            d("a", 1, false),
            d("b", 1, false),
            LspEvent::DiagnosticsRefresh,
            d("a", 2, false),
            d("a", 1, true),
            d("a", 3, false),
        ]);
        let shown: Vec<(String, i64, bool)> = kept
            .iter()
            .filter_map(|e| match e {
                LspEvent::Diagnostics {
                    uri,
                    version,
                    pulled,
                    ..
                } => Some((uri.clone(), version.unwrap(), *pulled)),
                _ => None,
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("b".into(), 1, false),
                ("a".into(), 1, true),
                ("a".into(), 3, false)
            ],
            "pushed and pulled sets are separate; order is kept"
        );
        assert!(matches!(kept[1], LspEvent::DiagnosticsRefresh));
    }

    fn item(label: &str, sort: &str, preselect: bool) -> oxide_lsp::CompletionItem {
        oxide_lsp::CompletionItem {
            label: label.into(),
            detail: None,
            kind: Some(3),
            sort_text: sort.into(),
            filter_text: label.into(),
            insert: label.into(),
            replace: None,
            snippet: false,
            additional: Vec::new(),
            documentation: None,
            label_detail: None,
            preselect,
            resolve: None,
            retrigger: false,
            deprecated: false,
        }
    }

    #[test]
    fn lsp_positions_in_a_saved_text() {
        let text = ropey::Rope::from_str("ab\né😀x\n");
        let at = |line, character| char_at_utf16(&text, oxide_lsp::Position { line, character });
        assert_eq!(at(0, 1), 1);
        // `😀` is two UTF-16 units: `x` is at column 3, char 5.
        assert_eq!(at(1, 3), 5);
        assert_eq!(at(1, 99), 6, "clamped to the line's end");
        assert_eq!(at(9, 0), 7, "past the last line: its start");
    }

    /// A server that stops by itself is started again, three times in a
    /// while (S25), then not.
    #[test]
    fn crashed_servers_restart_a_few_times() {
        let mut crashes = Vec::new();
        let now = Instant::now();
        for _ in 0..MAX_CRASHES {
            assert!(restart_after_crash(&mut crashes, now));
        }
        assert!(!restart_after_crash(&mut crashes, now), "too many lately");
        // Long ago ones don't count.
        let mut old = vec![now - CRASH_WINDOW - Duration::from_secs(1); MAX_CRASHES];
        assert!(restart_after_crash(&mut old, now));
        assert_eq!(old.len(), 1);
    }

    #[test]
    fn an_exact_match_comes_first_and_is_selected() {
        let buffer = oxide_text::Buffer::new("from_utf8");
        let items = || {
            vec![
                item("from_utf8_unchecked", "a", false),
                item("from_utf16_lossy", "b", true),
                item("from_utf8", "c", false),
                item("try_from_utf", "d", false),
            ]
        };
        let labels =
            |e: &[crate::completion::Entry]| e.iter().map(|e| e.label.clone()).collect::<Vec<_>>();
        let (e, selected) = completion_entries(&buffer, items(), "from_utf8", 0..9);
        assert_eq!(labels(&e)[0], "from_utf8");
        assert_eq!(selected, 0, "the exact match, not the server's pick");
        // No exact match: prefix matches in the server's order, its pick
        // selected.
        let (e, selected) = completion_entries(&buffer, items(), "from_ut", 0..7);
        assert_eq!(
            labels(&e),
            [
                "from_utf8_unchecked",
                "from_utf16_lossy",
                "from_utf8",
                "try_from_utf"
            ]
        );
        assert_eq!(selected, 1);
    }
}
