//! A language-server client that never blocks the UI thread (D-065, D-068).
//!
//! [`LspClient::spawn`] starts the server process with a writer thread
//! (owns its stdin) and a reader thread (parses its stdout). Every call on
//! the client only queues a message and returns: requests return an id at
//! once, and their results arrive later as [`LspEvent`]s, together with
//! pushed diagnostics, progress and status. After queueing events the
//! reader calls the `wake` callback, so the UI thread can drain them with
//! [`LspClient::events`] (`oxide_ui::Waker` fits).
//!
//! Server-to-client requests (`workspace/configuration`,
//! `window/workDoneProgress/create`, `client/registerCapability`) are
//! answered on the reader thread.
//!
//! A server written in Rust can run inside OxIDE instead (D-671):
//! [`register_in_process`] names it, and a command with that name starts
//! it on a thread of its own, talking over pipes as a process would.
//!
//! Positions are LSP's: line and UTF-16 column. `oxide_text::Buffer`
//! converts (`utf16_position`, `char_at_utf16`) and records edits as
//! [`TextChange`]s for incremental `didChange`.

use std::collections::HashMap;
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use log::{LogKind, LogLine, ServerLog};
pub use oxide_text::TextChange;
use serde_json::{Value, json};

/// `OXIDE_LSP_TRACE=1`: log every message in both directions (truncated).
fn trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDE_LSP_TRACE").is_some())
}

/// LSP's semantic token types (3.17), offered to servers: some keep
/// their legend to what the client names.
const SEMANTIC_TOKEN_TYPES: &[&str] = &[
    "namespace",
    "type",
    "class",
    "enum",
    "interface",
    "struct",
    "typeParameter",
    "parameter",
    "variable",
    "property",
    "enumMember",
    "event",
    "function",
    "method",
    "macro",
    "keyword",
    "modifier",
    "comment",
    "string",
    "number",
    "regexp",
    "operator",
    "decorator",
];

/// LSP's semantic token modifiers (3.17).
const SEMANTIC_TOKEN_MODIFIERS: &[&str] = &[
    "declaration",
    "definition",
    "readonly",
    "static",
    "deprecated",
    "abstract",
    "async",
    "modification",
    "documentation",
    "defaultLibrary",
];

/// A request we're waiting on.
pub type RequestId = i64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub line: u32,
    /// UTF-16 code units.
    pub character: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: Position,
    pub end: Position,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    Information,
    Hint,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Diagnostic {
    pub range: Range,
    pub severity: Severity,
    pub message: String,
    pub code: Option<String>,
    pub source: Option<String>,
    /// The server's own data, kept to send back with code action requests
    /// (D-519: Ruff keeps each problem's fix there).
    pub data: Option<Value>,
    /// LSP's tags (D-598): code that's unused or inactive (shown faded),
    /// and deprecated (struck through).
    pub unnecessary: bool,
    pub deprecated: bool,
    /// A page explaining the problem (`codeDescription.href`).
    pub href: Option<String>,
    /// Other places the problem involves, each with what the server says
    /// of it (`relatedInformation`: a borrow, where it's used later).
    pub related: Vec<Related>,
}

/// A place a diagnostic involves.
#[derive(Clone, Debug, PartialEq)]
pub struct Related {
    pub path: PathBuf,
    pub range: Range,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CompletionItem {
    pub label: String,
    pub detail: Option<String>,
    /// LSP `CompletionItemKind` number (2 = method, 3 = function, …).
    pub kind: Option<u32>,
    pub sort_text: String,
    pub filter_text: String,
    /// What to insert, and the range it replaces if the server said.
    pub insert: String,
    pub replace: Option<Range>,
    /// `insert` is an LSP snippet (`$1`, `${2:name}`, `$0`).
    pub snippet: bool,
    /// Other edits to make with it (e.g. adding a `use`), in document
    /// positions from before any of them.
    pub additional: Vec<(Range, String)>,
    /// Plain text or Markdown.
    pub documentation: Option<String>,
    /// Shown after the label (`labelDetails`: e.g. `(…)` and where an
    /// import comes from).
    pub label_detail: Option<String>,
    /// The server's pick.
    pub preselect: bool,
    /// The item as sent, if its edits come later from
    /// [`LspClient::resolve_completion`] (e.g. an auto-import).
    pub resolve: Option<Value>,
    /// Completion is asked for again once it's accepted (its command is
    /// `editor.action.triggerSuggest`: a folder in a path, D-685).
    pub retrigger: bool,
    /// The server marks it deprecated (`tags: [1]`, or the older
    /// `deprecated: true`).
    pub deprecated: bool,
}

/// An inlay hint: a label shown at a position.
#[derive(Clone, Debug, PartialEq)]
pub struct InlayHint {
    pub position: Position,
    /// The label's parts joined.
    pub label: String,
    /// 1 = type, 2 = parameter.
    pub kind: Option<u32>,
    pub padding_left: bool,
    pub padding_right: bool,
    /// What writes the hint into the code, when the server says (a type
    /// hint's annotation; D-533).
    pub text_edits: Vec<(Range, String)>,
}

/// Decode a `textDocument/foldingRange` result: (start line, end line),
/// sorted, those spanning lines only.
pub fn folding_ranges(v: &Value) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = folding_ranges_with_kinds(v)
        .into_iter()
        .map(|(a, b, _)| (a, b))
        .collect();
    out.dedup();
    out
}

/// As [`folding_ranges`], each with its kind when the server gives one
/// (`comment`, `imports`, `region`; S21's folding defaults).
pub fn folding_ranges_with_kinds(v: &Value) -> Vec<(u32, u32, Option<String>)> {
    let mut out: Vec<(u32, u32, Option<String>)> = v.as_array().map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|r| {
                let a = r["startLine"].as_u64()? as u32;
                let b = r["endLine"].as_u64()? as u32;
                let kind = r["kind"].as_str().map(String::from);
                (b > a).then_some((a, b, kind))
            })
            .collect()
    });
    out.sort();
    out.dedup_by(|x, y| x.0 == y.0 && x.1 == y.1);
    out
}

/// Decode a `textDocument/inlayHint` result.
pub fn inlay_hints(v: &Value) -> Vec<InlayHint> {
    v.as_array().map_or_else(Vec::new, |a| {
        a.iter()
            .map(|h| InlayHint {
                position: position(&h["position"]),
                label: match &h["label"] {
                    Value::String(s) => s.clone(),
                    Value::Array(parts) => {
                        parts.iter().filter_map(|p| p["value"].as_str()).collect()
                    }
                    _ => String::new(),
                },
                kind: h["kind"].as_u64().map(|k| k as u32),
                padding_left: h["paddingLeft"].as_bool().unwrap_or(false),
                padding_right: h["paddingRight"].as_bool().unwrap_or(false),
                text_edits: h["textEdits"].as_array().map_or_else(Vec::new, |a| {
                    a.iter()
                        .map(|e| {
                            (
                                range(&e["range"]),
                                e["newText"].as_str().unwrap_or("").to_string(),
                            )
                        })
                        .collect()
                }),
            })
            .filter(|h| !h.label.is_empty())
            .collect()
    })
}

/// One change of a [`WorkspaceEdit`].
#[derive(Clone, Debug, PartialEq)]
pub enum FileChange {
    /// Text edits to one document, in its positions as the server saw it
    /// (`version`, if it said, is the document version it computed them
    /// for). They don't overlap.
    Edit {
        uri: String,
        version: Option<i64>,
        edits: Vec<(Range, String)>,
    },
    /// Create a file (empty).
    Create {
        uri: String,
        overwrite: bool,
        ignore_if_exists: bool,
    },
}

/// Edits across files (`WorkspaceEdit`), in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorkspaceEdit {
    pub changes: Vec<FileChange>,
    /// It also renames or deletes files, which we don't do yet: refuse it
    /// rather than apply part of it.
    pub unsupported: bool,
    /// Where a snippet edit puts the caret, in the document as edited:
    /// its uri and the range its final tab stop covers (empty for `$0`, a
    /// name for `${0:var_name}`; D-600).
    pub cursor: Option<(String, Range)>,
}

/// A code action (⌥Enter): a quick fix, a refactoring, a source action.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeAction {
    pub title: String,
    /// `quickfix`, `refactor.extract`, `source`, …
    pub kind: Option<String>,
    /// The server's pick for the problem (shown first).
    pub preferred: bool,
    /// Why it can't be applied here, if it can't.
    pub disabled: Option<String>,
    /// Its edit; `None` until resolved ([`LspClient::resolve_code_action`])
    /// if the server computes edits lazily.
    pub edit: Option<WorkspaceEdit>,
    /// The action as sent, for resolving.
    pub raw: Value,
    /// Which of the caller's servers offered it (set by the caller when
    /// it asks several; D-519): resolve it and run its command there.
    pub server: usize,
}

impl CodeAction {
    /// The command to run to apply it, when it has no edit (a refactoring
    /// whose server computes the edit when the command runs and sends it
    /// back as `workspace/applyEdit`; D-519).
    pub fn command(&self) -> Option<&Value> {
        self.raw.get("command").filter(|c| c.is_object())
    }
}

/// Decode a `WorkspaceEdit`: `documentChanges` (with versions and file
/// operations) or the older `changes` map. Snippet edits (rust-analyzer's
/// `insertTextFormat: 2`, LSP 3.18's `SnippetTextEdit`) become their text,
/// and the final tab stop of the first becomes `cursor` (D-600).
pub fn workspace_edit(v: &Value) -> WorkspaceEdit {
    let mut cursor: Option<(String, Range)> = None;
    let mut text_edits = |a: &Value, uri: &str| -> Vec<(Range, String)> {
        let Some(a) = a.as_array() else {
            return Vec::new();
        };
        let mut edits = Vec::new();
        // (index of the edit, stop's range in its text as (line, UTF-16)).
        let mut stop = None;
        for e in a {
            let r = range(&e["range"]);
            let snippet = if let Some(s) = e["snippet"]["value"].as_str() {
                Some(s)
            } else if e["insertTextFormat"].as_u64() == Some(2) {
                e["newText"].as_str()
            } else {
                None
            };
            match snippet {
                Some(sn) => {
                    let (text, at) = expand_snippet(sn);
                    if stop.is_none() {
                        stop = Some((edits.len(), at, text.clone()));
                    }
                    edits.push((r, text));
                }
                None => edits.push((r, e["newText"].as_str().unwrap_or("").to_string())),
            }
        }
        if cursor.is_none()
            && let Some((i, at, text)) = stop
        {
            let start = edited_position(&edits, i);
            let within = |chars: usize| {
                let before: String = text.chars().take(chars).collect();
                let lines = before.matches('\n').count() as u32;
                let last = before.rsplit('\n').next().unwrap_or("");
                let col = last.encode_utf16().count() as u32;
                if lines == 0 {
                    Position {
                        line: start.line,
                        character: start.character + col,
                    }
                } else {
                    Position {
                        line: start.line + lines,
                        character: col,
                    }
                }
            };
            cursor = Some((
                uri.to_string(),
                Range {
                    start: within(at.start),
                    end: within(at.end),
                },
            ));
        }
        edits
    };
    let mut out = WorkspaceEdit::default();
    if let Some(changes) = v["documentChanges"].as_array() {
        for c in changes {
            match c["kind"].as_str() {
                None => {
                    let uri = c["textDocument"]["uri"].as_str().unwrap_or("").to_string();
                    out.changes.push(FileChange::Edit {
                        edits: text_edits(&c["edits"], &uri),
                        uri,
                        version: c["textDocument"]["version"].as_i64(),
                    })
                }
                Some("create") => out.changes.push(FileChange::Create {
                    uri: c["uri"].as_str().unwrap_or("").to_string(),
                    overwrite: c["options"]["overwrite"].as_bool().unwrap_or(false),
                    ignore_if_exists: c["options"]["ignoreIfExists"].as_bool().unwrap_or(false),
                }),
                Some(_) => out.unsupported = true,
            }
        }
    } else if let Some(map) = v["changes"].as_object() {
        for (uri, edits) in map {
            out.changes.push(FileChange::Edit {
                uri: uri.clone(),
                version: None,
                edits: text_edits(edits, uri),
            });
        }
    }
    out.cursor = cursor;
    out
}

/// Where edit `i`'s text starts once all of `edits` (one document's, not
/// overlapping) are applied.
fn edited_position(edits: &[(Range, String)], i: usize) -> Position {
    let at = edits[i].0.start;
    let key = |p: Position| (p.line, p.character);
    let (mut line, mut character) = (at.line as i64, at.character as i64);
    // Edits before it, last first, so each one's own range is as written.
    let mut before: Vec<&(Range, String)> = edits
        .iter()
        .enumerate()
        .filter(|(j, (r, _))| *j != i && key(r.end) <= key(at))
        .map(|(_, e)| e)
        .collect();
    before.sort_by_key(|(r, _)| std::cmp::Reverse(key(r.start)));
    for (r, text) in before {
        let lines = text.matches('\n').count() as i64;
        let last = text
            .rsplit('\n')
            .next()
            .unwrap_or("")
            .encode_utf16()
            .count() as i64;
        let removed = r.end.line as i64 - r.start.line as i64;
        if r.end.line as i64 == line {
            // On our line: the column moves to after the new text.
            let end_col = if lines == 0 {
                r.start.character as i64 + last
            } else {
                last
            };
            character = end_col + (character - r.end.character as i64);
        }
        line += lines - removed;
    }
    Position {
        line: line.max(0) as u32,
        character: character.max(0) as u32,
    }
}

/// An LSP snippet's text, and the chars its final tab stop covers (`$0`,
/// else the first stop; the text's end if it has none).
pub fn expand_snippet(snippet: &str) -> (String, std::ops::Range<usize>) {
    let mut out = String::new();
    let mut n = 0usize; // chars in `out`
    // (stop number, range), in order found.
    let mut stops: Vec<(u32, std::ops::Range<usize>)> = Vec::new();
    // Open `${n:` placeholders: (number, start).
    let mut open: Vec<(u32, usize)> = Vec::new();
    let mut chars = snippet.chars().peekable();
    let push = |c: char, out: &mut String, n: &mut usize| {
        out.push(c);
        *n += 1;
    };
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(&next) = chars.peek()
                    && matches!(next, '$' | '}' | '\\')
                {
                    chars.next();
                    push(next, &mut out, &mut n);
                } else {
                    push(c, &mut out, &mut n);
                }
            }
            '$' => match chars.peek() {
                Some(d) if d.is_ascii_digit() => {
                    let mut num = 0u32;
                    while let Some(d) = chars.peek().and_then(|d| d.to_digit(10)) {
                        num = num * 10 + d;
                        chars.next();
                    }
                    stops.push((num, n..n));
                }
                Some('{') => {
                    chars.next();
                    let mut num = 0u32;
                    while let Some(d) = chars.peek().and_then(|d| d.to_digit(10)) {
                        num = num * 10 + d;
                        chars.next();
                    }
                    match chars.next() {
                        Some(':') => open.push((num, n)),
                        // `${1|a,b|}`: the first choice.
                        Some('|') => {
                            let mut first = true;
                            let start = n;
                            for c in chars.by_ref() {
                                if c == '|' {
                                    break;
                                }
                                if c == ',' {
                                    first = false;
                                } else if first {
                                    push(c, &mut out, &mut n);
                                }
                            }
                            chars.next(); // '}'
                            stops.push((num, start..n));
                        }
                        _ => stops.push((num, n..n)), // `${n}`
                    }
                }
                _ => push(c, &mut out, &mut n),
            },
            '}' if !open.is_empty() => {
                let (num, start) = open.pop().expect("open");
                stops.push((num, start..n));
            }
            _ => push(c, &mut out, &mut n),
        }
    }
    let at = stops
        .iter()
        .find(|(k, _)| *k == 0)
        .or_else(|| stops.iter().filter(|(k, _)| *k > 0).min_by_key(|(k, _)| *k))
        .map_or(n..n, |(_, r)| r.clone());
    (out, at)
}

/// Decode one entry of a `textDocument/codeAction` result. Bare commands
/// (no edit, only a command to run) are skipped: we don't run commands.
pub fn code_action(v: &Value) -> Option<CodeAction> {
    if v["command"].is_string() {
        return None; // a `Command`, not a `CodeAction`
    }
    Some(CodeAction {
        title: v["title"].as_str()?.to_string(),
        kind: v["kind"].as_str().map(str::to_string),
        preferred: v["isPreferred"].as_bool().unwrap_or(false),
        disabled: v["disabled"]["reason"].as_str().map(str::to_string),
        edit: v.get("edit").filter(|e| e.is_object()).map(workspace_edit),
        raw: v.clone(),
        server: 0,
    })
}

fn diagnostic_json(d: &Diagnostic) -> Value {
    let pos = |p: Position| json!({ "line": p.line, "character": p.character });
    let mut v = json!({
        "range": { "start": pos(d.range.start), "end": pos(d.range.end) },
        "severity": match d.severity {
            Severity::Error => 1,
            Severity::Warning => 2,
            Severity::Information => 3,
            Severity::Hint => 4,
        },
        "message": d.message,
    });
    if let Some(c) = &d.code {
        v["code"] = json!(c);
    }
    if let Some(s) = &d.source {
        v["source"] = json!(s);
    }
    if let Some(data) = &d.data {
        v["data"] = data.clone();
    }
    v
}

/// The server's semantic token types and modifiers: a token's `ty`
/// indexes `types`, and bit `i` of its `mods` stands for `modifiers[i]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SemanticLegend {
    pub types: Vec<String>,
    pub modifiers: Vec<String>,
}

/// One semantic token, in absolute positions (line, UTF-16 column and
/// length; a token never spans lines).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SemanticToken {
    pub line: u32,
    pub start: u32,
    pub length: u32,
    pub ty: u32,
    pub mods: u32,
}

/// Decode LSP's relative token encoding: five numbers per token
/// (delta line, delta start, length, type, modifiers), where the start is
/// relative to the previous token's only on the same line.
pub fn decode_semantic_tokens(data: &[u64]) -> Vec<SemanticToken> {
    let mut out = Vec::with_capacity(data.len() / 5);
    let (mut line, mut start) = (0u32, 0u32);
    for t in data.as_chunks::<5>().0 {
        let dl = t[0] as u32;
        if dl > 0 {
            line += dl;
            start = 0;
        }
        start += t[1] as u32;
        out.push(SemanticToken {
            line,
            start,
            length: t[2] as u32,
            ty: t[3] as u32,
            mods: t[4] as u32,
        });
    }
    out
}

/// One signature of a call (`textDocument/signatureHelp`).
#[derive(Clone, Debug, PartialEq)]
pub struct Signature {
    /// e.g. `fn route(self, path: &str, method_router: MethodRouter<S>) -> Self`.
    pub label: String,
    /// Each parameter's bytes in `label`.
    pub params: Vec<std::ops::Range<usize>>,
    /// The parameter the caret is in.
    pub active: Option<usize>,
    pub documentation: Option<String>,
}

/// Signature help: the call's signatures, the one that applies first.
pub fn signatures(v: &Value) -> Vec<Signature> {
    let Some(sigs) = v["signatures"].as_array() else {
        return Vec::new();
    };
    let top_active = v["activeParameter"].as_u64();
    let mut out: Vec<Signature> = sigs
        .iter()
        .filter_map(|s| {
            let label = s["label"].as_str()?.to_string();
            // UTF-16 offsets into the label → bytes.
            let byte_of = |u: u64| {
                let mut n = 0u64;
                for (b, c) in label.char_indices() {
                    if n >= u {
                        return b;
                    }
                    n += c.len_utf16() as u64;
                }
                label.len()
            };
            let mut from = 0;
            let params = s["parameters"].as_array().map_or_else(Vec::new, |ps| {
                ps.iter()
                    .filter_map(|p| match &p["label"] {
                        Value::String(text) => {
                            let at = label[from..].find(text.as_str())? + from;
                            from = at + text.len();
                            Some(at..at + text.len())
                        }
                        Value::Array(a) => {
                            Some(byte_of(a.first()?.as_u64()?)..byte_of(a.get(1)?.as_u64()?))
                        }
                        _ => None,
                    })
                    .collect()
            });
            let documentation = match &s["documentation"] {
                Value::String(d) => Some(d.clone()),
                Value::Object(o) => o.get("value").and_then(Value::as_str).map(str::to_string),
                _ => None,
            };
            Some(Signature {
                active: s["activeParameter"]
                    .as_u64()
                    .or(top_active)
                    .map(|a| a as usize),
                label,
                params,
                documentation,
            })
        })
        .collect();
    // The active signature first.
    if let Some(a) = v["activeSignature"].as_u64().map(|a| a as usize)
        && a < out.len()
    {
        let s = out.remove(a);
        out.insert(0, s);
    }
    out
}

/// A place in a document.
#[derive(Clone, Debug, PartialEq)]
pub struct Location {
    pub uri: String,
    pub range: Range,
}

/// What [`LspClient::goto`] looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Goto {
    Definition,
    Implementation,
    TypeDefinition,
    /// Its declaration: for an implementation's member, the interface's
    /// (D-482).
    Declaration,
    /// Usages, without the declaration (IntelliJ's Find Usages).
    References,
}

/// A `workspace/symbol` result (LSP `SymbolInformation` or
/// `WorkspaceSymbol`).
#[derive(Clone, Debug, PartialEq)]
pub struct WorkspaceSymbol {
    pub name: String,
    /// LSP `SymbolKind` (5 class, 10 enum, 11 interface, 12 function,
    /// 23 struct, …).
    pub kind: u32,
    pub container: Option<String>,
    pub uri: String,
    /// Where it is, if the server said (it may resolve it lazily).
    pub range: Option<Range>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LspEvent {
    /// `initialize` answered; the server's name and version, and its
    /// semantic token legend if it offers semantic tokens.
    Initialized {
        server: String,
        semantic_legend: Option<SemanticLegend>,
    },
    /// `window/showMessage` (or a `showMessageRequest`, answered with no
    /// choice): something it wants the user to see, by LSP's
    /// `MessageType` (1 error, 2 warning, 3 info, 4 log). Also in its log
    /// (D-1120).
    Message { level: u8, text: String },
    /// `initialize` refused (D-370): why. The server won't work; it's
    /// shut down.
    InitializeFailed { message: String },
    /// Work-done progress (rust-analyzer: indexing, cache priming…).
    /// Several can run at once, told apart by `token`.
    Progress {
        token: String,
        title: String,
        message: Option<String>,
        percentage: Option<u32>,
        done: bool,
    },
    /// rust-analyzer's `experimental/serverStatus`: quiescent = loaded,
    /// primed and idle.
    Status {
        quiescent: bool,
        message: Option<String>,
    },
    /// Diagnostics for a document: pulled (the answer to
    /// [`LspClient::pull_diagnostics`]) or pushed (`publishDiagnostics`;
    /// rust-analyzer pushes its `cargo check`/`clippy` results this way
    /// when the client pulls the rest).
    Diagnostics {
        uri: String,
        version: Option<i64>,
        items: Vec<Diagnostic>,
        pulled: bool,
    },
    /// The server asked us to pull diagnostics again
    /// (`workspace/diagnostic/refresh`, e.g. after indexing).
    DiagnosticsRefresh,
    /// Semantic tokens for `uri` as of document `version` (the result of
    /// [`LspClient::semantic_tokens`]).
    SemanticTokens {
        uri: String,
        version: i64,
        tokens: Vec<SemanticToken>,
    },
    /// The server asked us to fetch semantic tokens again
    /// (`workspace/semanticTokens/refresh`, e.g. after indexing).
    SemanticTokensRefresh,
    /// The result of [`LspClient::resolve_completion`]: the item's other
    /// edits (e.g. an import), and its detail and documentation (a server
    /// may send them only now; D-1123).
    CompletionResolved {
        id: RequestId,
        additional: Vec<(Range, String)>,
        detail: Option<String>,
        documentation: Option<String>,
    },
    /// The result of [`LspClient::signature_help`]: empty when the caret
    /// isn't in a call.
    SignatureHelp {
        id: RequestId,
        signatures: Vec<Signature>,
    },
    /// The result of [`LspClient::hover`]: Markdown, and the range it's
    /// about.
    Hover {
        id: RequestId,
        markdown: Option<String>,
        range: Option<Range>,
    },
    /// The result of [`LspClient::request`] (D-595), as the server sent it.
    Answered { id: RequestId, result: Value },
    /// The result of [`LspClient::document_highlight`] (D-586): the
    /// symbol's uses in the document, each with whether it writes it.
    DocumentHighlights {
        id: RequestId,
        highlights: Vec<(Range, bool)>,
    },
    /// The result of [`LspClient::goto`], with the round trip time.
    Locations {
        id: RequestId,
        locations: Vec<Location>,
        ms: f32,
    },
    /// The result of [`LspClient::workspace_symbols`], with the round trip
    /// time.
    WorkspaceSymbols {
        id: RequestId,
        symbols: Vec<WorkspaceSymbol>,
        ms: f32,
    },
    /// The result of [`LspClient::completion`], with the round trip time.
    Completion {
        id: RequestId,
        items: Vec<CompletionItem>,
        ms: f32,
    },
    /// The result of [`LspClient::code_actions`].
    CodeActions {
        id: RequestId,
        actions: Vec<CodeAction>,
    },
    /// The result of [`LspClient::resolve_code_action`]: the action with
    /// its edit.
    CodeActionResolved {
        id: RequestId,
        action: Option<CodeAction>,
    },
    /// The server asks for an edit to be made (`workspace/applyEdit`):
    /// what a command it was asked to run does (D-519). Answered "applied".
    ApplyEdit { edit: WorkspaceEdit },
    /// The server asks for a rename to start at `at` (LSP line, UTF-16
    /// column) in `uri`: what it just named (an extracted constant) is
    /// there (D-520).
    RenameAt { uri: String, at: (u32, u32) },
    /// Inlay hints for `uri` at document `version`, for lines `lines`
    /// (the result of [`LspClient::inlay_hints`]).
    InlayHints {
        uri: String,
        version: i64,
        lines: (u32, u32),
        hints: Vec<InlayHint>,
    },
    /// What folds in `uri` at document `version`, as (first line, last
    /// line), by first line (the result of [`LspClient::folding_ranges`],
    /// D-214).
    FoldingRanges {
        uri: String,
        version: i64,
        ranges: Vec<(u32, u32)>,
        /// Those with a kind (S21): (start, end, kind).
        kinds: Vec<(u32, u32, String)>,
    },
    /// The server asked us to fetch inlay hints again
    /// (`workspace/inlayHint/refresh`, e.g. after indexing).
    InlayHintsRefresh,
    /// The result of [`LspClient::prepare_rename`]: what can be renamed
    /// there (its range, and the text to start from), or nothing.
    PrepareRename {
        id: RequestId,
        range: Option<Range>,
        placeholder: Option<String>,
    },
    /// The result of [`LspClient::rename`]: the edits (`None`: nothing to
    /// change).
    Renamed {
        id: RequestId,
        edit: Option<WorkspaceEdit>,
    },
    /// The result of [`LspClient::will_rename_files`]: edits to make
    /// before the files move (`None`: none).
    WillRenameFiles {
        id: RequestId,
        edit: Option<WorkspaceEdit>,
    },
    /// The result of [`LspClient::formatting`]: edits to the document
    /// (none if it's formatted already).
    Formatted {
        id: RequestId,
        edits: Vec<(Range, String)>,
    },
    /// A request failed (including cancellation).
    RequestFailed { id: RequestId, message: String },
    /// The server's stdout closed.
    Exited,
}

/// What a pending request was, so its response can be decoded.
#[derive(Clone, Copy)]
enum Pending {
    Initialize,
    Completion(Instant),
    /// A pull for `uri` at document `version`.
    Diagnostics {
        uri_index: usize,
        version: i64,
        sent: Instant,
    },
    /// Semantic tokens for `uri` at document `version`.
    SemanticTokens {
        uri_index: usize,
        version: i64,
    },
    WorkspaceSymbols(Instant),
    Locations(Instant),
    Resolve,
    Hover,
    DocumentHighlight,
    Request,
    SignatureHelp,
    CodeActions,
    ResolveCodeAction,
    ExecuteCommand,
    PrepareRename,
    Rename,
    WillRenameFiles,
    Formatting,
    /// Inlay hints for `uri` at `version`, lines `lines`.
    InlayHints {
        uri_index: usize,
        version: i64,
        lines: (u32, u32),
    },
    /// Folding ranges for `uri` at `version`.
    FoldingRanges {
        uri_index: usize,
        version: i64,
    },
    Ignore,
}

struct Shared {
    pending: Mutex<HashMap<RequestId, Pending>>,
    /// URIs of pulled documents (`Pending` stays `Copy`).
    uris: Mutex<Vec<String>>,
    next_id: AtomicI64,
    /// The server asks to hear about file renames before they happen
    /// (`workspace.fileOperations.willRename`, D-248).
    will_rename: std::sync::atomic::AtomicBool,
    /// The server takes only whole documents (`textDocumentSync` Full,
    /// e.g. taplo; D-330).
    full_sync: std::sync::atomic::AtomicBool,
    /// The server's `capabilities`, once it has answered `initialize`.
    capabilities: Mutex<Option<Value>>,
    /// The server has answered `initialize` (or failed to): until then the
    /// writer holds back our other requests and notifications, as LSP
    /// says (D-463: a server that drops `initialized` sent early never
    /// imports its project).
    answered: std::sync::atomic::AtomicBool,
    /// Each document's indentation, by URI (D-520): tab size and whether
    /// it indents with spaces. Sent with formatting requests, and answered
    /// when a server asks for a document's `formattingOptions`.
    indents: Mutex<HashMap<String, (u32, bool)>>,
    /// What it said and what became of it (D-1120).
    log: ServerLog,
    /// Files the server asked us to watch for it, by registration id
    /// (D-1122).
    watchers: Mutex<Vec<(String, watch::Watcher)>>,
    /// Bumped when they change.
    watchers_changed: std::sync::atomic::AtomicU64,
}

/// How to start a server: the program, its arguments, and environment
/// variables (D-329); and whether it's offered to have files watched
/// for it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServerCommand {
    pub program: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// Offer `workspace/didChangeWatchedFiles` registrations (D-1122): the
    /// server says which files it wants to hear about, and the client
    /// tells it ([`LspClient::watches`]). Offered only to servers that
    /// need it: one offered it may stop watching the disk itself.
    pub client_watches: bool,
}

/// [`LspClient::file_notifier`]'s: sends `workspace/didChangeWatchedFiles`
/// for the changes the server's watchers match.
#[derive(Clone)]
pub struct FileNotifier {
    shared: Arc<Shared>,
    out: Sender<Value>,
}

impl FileNotifier {
    /// Tell the server of `changes` its watchers match; how many.
    pub fn send(&self, changes: &[(PathBuf, DiskChange)]) -> usize {
        let matched: Vec<(String, DiskChange)> = {
            let watchers = self.shared.watchers.lock().unwrap();
            changes
                .iter()
                .filter(|(p, c)| watchers.iter().any(|(_, w)| w.matches(p, *c)))
                .map(|(p, c)| (path_to_uri(p), *c))
                .collect()
        };
        if !matched.is_empty() {
            let _ = self.out.send(json!({
                "jsonrpc": "2.0",
                "method": "workspace/didChangeWatchedFiles",
                "params": file_changes_json(&matched),
            }));
        }
        matched.len()
    }
}

pub struct LspClient {
    out: Sender<Value>,
    events: Receiver<LspEvent>,
    shared: Arc<Shared>,
    /// The server's process; `None` for one in process (D-671), which
    /// ends when it's told to exit or its input closes.
    /// Shared with the reader, which reaps it when its output ends and
    /// logs how it ended (D-1120); `None` once reaped.
    child: Option<Arc<Mutex<Option<Child>>>>,
    root: PathBuf,
}

/// A language server that runs inside OxIDE (D-671): it reads the
/// client's messages from the first stream and writes its own to the
/// second (LSP's `Content-Length` framing; [`read_message`] and
/// [`write_message`]), returning when its input ends or it's told to
/// exit. It runs on a thread of its own.
pub type InProcessServer = fn(Box<dyn io::Read + Send>, Box<dyn Write + Send>);

/// The in-process servers, by the command that starts them.
static IN_PROCESS: Mutex<Vec<(&'static str, InProcessServer)>> = Mutex::new(Vec::new());

/// Let `command` start `serve` in process rather than a program by that
/// name (D-671): a language's own server, written in Rust. Registering it
/// again replaces it.
pub fn register_in_process(command: &'static str, serve: InProcessServer) {
    let mut v = IN_PROCESS.lock().unwrap();
    v.retain(|(c, _)| *c != command);
    v.push((command, serve));
}

/// A request servers send the client that a language answers (S25: the
/// JSON server's `vscode/content`, a schema's text): on a thread of its
/// own (it may fetch), its result or an error message.
pub type ClientRequestHandler = fn(&Value) -> Result<Value, String>;

static CLIENT_REQUESTS: Mutex<Vec<(&'static str, ClientRequestHandler)>> = Mutex::new(Vec::new());

/// Answer servers' `method` requests with `handler`. Registering it again
/// replaces it.
pub fn register_client_request(method: &'static str, handler: ClientRequestHandler) {
    let mut v = CLIENT_REQUESTS.lock().unwrap();
    v.retain(|(m, _)| *m != method);
    v.push((method, handler));
}

fn client_request(method: &str) -> Option<ClientRequestHandler> {
    CLIENT_REQUESTS
        .lock()
        .unwrap()
        .iter()
        .find(|(m, _)| *m == method)
        .map(|(_, h)| *h)
}

/// The in-process server `command` names, if any.
pub fn in_process(command: &str) -> Option<InProcessServer> {
    IN_PROCESS
        .lock()
        .unwrap()
        .iter()
        .find(|(c, _)| *c == command)
        .map(|(_, s)| *s)
}

/// `FileRename`s: `oldUri`, `newUri`.
/// `didChangeWatchedFiles`' parameters: each file changed (2), or deleted
/// (3) where it's gone.
fn file_changes_json(changes: &[(String, DiskChange)]) -> Value {
    let changes: Vec<Value> = changes
        .iter()
        .map(|(uri, change)| json!({ "uri": uri, "type": change.code() }))
        .collect();
    json!({ "changes": changes })
}

/// A completion item's `documentation`: a string or `MarkupContent`.
fn documentation_text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Object(o) => o.get("value").and_then(|v| v.as_str()).map(str::to_string),
        _ => None,
    }
}

/// `client/registerCapability`'s file watchers (D-1122), kept by
/// registration id.
fn register_watchers(shared: &Shared, params: &Value) {
    let mut added = false;
    let mut watchers = shared.watchers.lock().unwrap();
    for r in params["registrations"].as_array().into_iter().flatten() {
        if r["method"] != "workspace/didChangeWatchedFiles" {
            continue;
        }
        let id = r["id"].as_str().unwrap_or_default().to_string();
        for w in r["registerOptions"]["watchers"]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(w) = watch::Watcher::parse(w) {
                watchers.push((id.clone(), w));
                added = true;
            }
        }
    }
    if added {
        shared.watchers_changed.fetch_add(1, Ordering::Relaxed);
    }
}

/// `client/unregisterCapability` (`unregisterations`, as LSP spells it):
/// its file watchers dropped.
fn unregister_watchers(shared: &Shared, params: &Value) {
    let mut watchers = shared.watchers.lock().unwrap();
    let before = watchers.len();
    for u in params["unregisterations"].as_array().into_iter().flatten() {
        if u["method"] == "workspace/didChangeWatchedFiles" {
            watchers.retain(|(id, _)| u["id"].as_str() != Some(id));
        }
    }
    if watchers.len() != before {
        shared.watchers_changed.fetch_add(1, Ordering::Relaxed);
    }
}

fn rename_files_json(files: &[(String, String)]) -> Value {
    Value::Array(
        files
            .iter()
            .map(|(a, b)| json!({ "oldUri": a, "newUri": b }))
            .collect(),
    )
}

/// The path of a `file://` URI (undoing percent-encoding); `None` for
/// other schemes.
pub fn uri_to_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = std::str::from_utf8(&bytes[i + 1..i + 3])
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(PathBuf::from(String::from_utf8(out).ok()?))
}

/// `file://` URI for an absolute path (percent-encodes what needs it).
pub fn path_to_uri(path: &Path) -> String {
    let mut s = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' => {
                s.push(b as char)
            }
            _ => s.push_str(&format!("%{b:02X}")),
        }
    }
    s
}

/// Read one `Content-Length`-framed message; `None` at end of stream.
pub fn read_message(r: &mut impl BufRead) -> io::Result<Option<Value>> {
    let mut len = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some(v) = line.strip_prefix("Content-Length: ") {
            len = v.trim().parse::<usize>().ok();
        }
    }
    let len = len.ok_or_else(|| io::Error::other("missing Content-Length"))?;
    let mut buf = vec![0; len];
    r.read_exact(&mut buf)?;
    serde_json::from_slice(&buf)
        .map(Some)
        .map_err(io::Error::other)
}

/// Write one framed message.
pub fn write_message(w: &mut impl Write, msg: &Value) -> io::Result<()> {
    let body = serde_json::to_vec(msg).map_err(io::Error::other)?;
    write!(w, "Content-Length: {}\r\n\r\n", body.len())?;
    w.write_all(&body)?;
    w.flush()
}

fn position(v: &Value) -> Position {
    Position {
        line: v["line"].as_u64().unwrap_or(0) as u32,
        character: v["character"].as_u64().unwrap_or(0) as u32,
    }
}

/// Decode an LSP `Range`.
pub fn range_json(v: &Value) -> Range {
    range(v)
}

fn range(v: &Value) -> Range {
    Range {
        start: position(&v["start"]),
        end: position(&v["end"]),
    }
}

fn position_json(p: (u32, u32)) -> Value {
    json!({ "line": p.0, "character": p.1 })
}

fn diagnostic(v: &Value) -> Diagnostic {
    Diagnostic {
        range: range(&v["range"]),
        severity: match v["severity"].as_u64() {
            Some(1) => Severity::Error,
            Some(2) => Severity::Warning,
            Some(3) => Severity::Information,
            _ => Severity::Hint,
        },
        message: v["message"].as_str().unwrap_or("").to_string(),
        code: match &v["code"] {
            Value::String(s) => Some(s.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        },
        source: v["source"].as_str().map(str::to_string),
        data: v.get("data").filter(|d| !d.is_null()).cloned(),
        unnecessary: tagged(v, 1),
        deprecated: tagged(v, 2),
        href: v["codeDescription"]["href"].as_str().map(str::to_string),
        related: v["relatedInformation"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| {
                Some(Related {
                    path: uri_to_path(r["location"]["uri"].as_str()?)?,
                    range: range(&r["location"]["range"]),
                    message: r["message"].as_str().unwrap_or("").to_string(),
                })
            })
            .collect(),
    }
}

/// Whether diagnostic `v` has LSP tag `tag` (1 unnecessary, 2 deprecated).
fn tagged(v: &Value, tag: u64) -> bool {
    v["tags"]
        .as_array()
        .is_some_and(|t| t.iter().any(|x| x.as_u64() == Some(tag)))
}

/// Decode a `textDocument/completion` result (a list or a CompletionList).
pub fn completion_items(result: &Value) -> Vec<CompletionItem> {
    let items = result.get("items").unwrap_or(result);
    let Some(items) = items.as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .map(|i| {
            let label = i["label"].as_str().unwrap_or("").to_string();
            let (insert, replace) = match i.get("textEdit") {
                // TextEdit, or InsertReplaceEdit (use its `replace` range).
                Some(e) => (
                    e["newText"].as_str().unwrap_or(&label).to_string(),
                    e.get("range").or_else(|| e.get("replace")).map(range),
                ),
                None => (i["insertText"].as_str().unwrap_or(&label).to_string(), None),
            };
            let documentation = documentation_text(&i["documentation"]);
            // `labelDetails`: `detail` follows the label (`(…)`, an import),
            // `description` (a type) goes right, unless `detail` says more.
            let ld = &i["labelDetails"];
            let label_detail = ld["detail"].as_str().unwrap_or("").to_string();
            CompletionItem {
                snippet: i["insertTextFormat"].as_u64() == Some(2),
                additional: i["additionalTextEdits"]
                    .as_array()
                    .map_or_else(Vec::new, |a| {
                        a.iter()
                            .map(|e| {
                                (
                                    range(&e["range"]),
                                    e["newText"].as_str().unwrap_or("").to_string(),
                                )
                            })
                            .collect()
                    }),
                documentation,
                label_detail: (!label_detail.is_empty()).then_some(label_detail),
                preselect: i["preselect"].as_bool().unwrap_or(false),
                resolve: i.get("data").map(|_| i.clone()),
                retrigger: i["command"]["command"].as_str() == Some("editor.action.triggerSuggest"),
                deprecated: i["deprecated"].as_bool().unwrap_or(false)
                    || i["tags"]
                        .as_array()
                        .is_some_and(|t| t.iter().any(|t| t.as_u64() == Some(1))),
                detail: i["detail"]
                    .as_str()
                    .or(ld["description"].as_str())
                    .map(str::to_string),
                kind: i["kind"].as_u64().map(|k| k as u32),
                sort_text: i["sortText"].as_str().unwrap_or(&label).to_string(),
                filter_text: i["filterText"].as_str().unwrap_or(&label).to_string(),
                insert,
                replace,
                label,
            }
        })
        .collect()
}

/// A started server's ends: its process (none in process), its standard
/// error, its input and its output.
type Transport = (
    Option<Child>,
    Option<std::process::ChildStderr>,
    Box<dyn Write + Send>,
    Box<dyn io::Read + Send>,
);

impl LspClient {
    /// Start `command` (e.g. `rust-analyzer`) for the workspace at `root`
    /// and send `initialize`. `settings` go both in `initializationOptions`
    /// and in answers to `workspace/configuration`. `wake` is called (on
    /// the reader thread) whenever events are queued.
    pub fn spawn(
        command: &str,
        root: &Path,
        settings: Value,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let cmd = ServerCommand {
            program: command.to_string(),
            ..ServerCommand::default()
        };
        Self::spawn_with(&cmd, root, settings, None, wake)
    }

    /// [`spawn`](Self::spawn) with arguments and environment (a Node
    /// server's `--stdio`, or `npx`; D-329), and `init_options` for
    /// `initializationOptions` when the server wants other than its
    /// settings there. The settings also go out once as
    /// `workspace/didChangeConfiguration` (servers that are pushed them
    /// rather than ask).
    pub fn spawn_with(
        cmd: &ServerCommand,
        root: &Path,
        settings: Value,
        init_options: Option<Value>,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Self> {
        Self::spawn_logged(cmd, root, settings, init_options, ServerLog::new(), wake)
    }

    /// [`spawn_with`](Self::spawn_with), writing to `log` (D-1120): its
    /// standard error, its log messages, how it ends, and (while tracing)
    /// every message. A log kept across restarts keeps what the last
    /// process said.
    pub fn spawn_logged(
        cmd: &ServerCommand,
        root: &Path,
        settings: Value,
        init_options: Option<Value>,
        log: ServerLog,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let wake = Arc::new(wake);
        let command_line = std::iter::once(cmd.program.as_str())
            .chain(cmd.args.iter().map(String::as_str))
            .collect::<Vec<_>>()
            .join(" ");
        let (child, stderr, mut stdin, stdout): Transport = match in_process(&cmd.program) {
            // On a thread, over pipes (D-671).
            Some(serve) => {
                let (from_client, to_server) = io::pipe()?;
                let (from_server, to_client) = io::pipe()?;
                std::thread::Builder::new()
                    .name(format!("lsp-{}", cmd.program))
                    .spawn(move || serve(Box::new(from_client), Box::new(to_client)))?;
                log.push(LogKind::Ide, &format!("Started {command_line} in OxIDE"));
                (None, None, Box::new(to_server), Box::new(from_server))
            }
            None => {
                let spawned = Command::new(&cmd.program)
                    .args(&cmd.args)
                    .envs(cmd.env.iter().map(|(k, v)| (k, v)))
                    .current_dir(root)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn();
                let mut child = match spawned {
                    Ok(c) => c,
                    Err(e) => {
                        log.error(&format!("Couldn't start {command_line}: {e}"));
                        return Err(e);
                    }
                };
                log.push(
                    LogKind::Ide,
                    &format!(
                        "Started {command_line} in {} (process {})",
                        root.display(),
                        child.id()
                    ),
                );
                let stdin = child.stdin.take().unwrap();
                let stdout = child.stdout.take().unwrap();
                let stderr = child.stderr.take();
                (Some(child), stderr, Box::new(stdin), Box::new(stdout))
            }
        };
        let child = child.map(|c| Arc::new(Mutex::new(Some(c))));
        // Its standard error, a line at a time, into the log; a wake
        // while someone shows it.
        let stderr_reader = match stderr {
            Some(err) => {
                let log = log.clone();
                let wake = wake.clone();
                Some(
                    std::thread::Builder::new()
                        .name("lsp-stderr".into())
                        .spawn(move || {
                            let mut r = BufReader::new(err);
                            let mut line = Vec::new();
                            loop {
                                line.clear();
                                match r.read_until(b'\n', &mut line) {
                                    Ok(0) | Err(_) => return,
                                    Ok(_) => {
                                        log.push(LogKind::Stderr, &String::from_utf8_lossy(&line));
                                        if log.watched() {
                                            (*wake)();
                                        }
                                    }
                                }
                            }
                        })?,
                )
            }
            None => None,
        };
        let (out, out_rx) = channel::<Value>();
        let (events_tx, events) = channel();
        let shared = Arc::new(Shared {
            pending: Mutex::new(HashMap::new()),
            uris: Mutex::new(Vec::new()),
            next_id: AtomicI64::new(1),
            will_rename: std::sync::atomic::AtomicBool::new(false),
            full_sync: std::sync::atomic::AtomicBool::new(false),
            capabilities: Mutex::new(None),
            answered: std::sync::atomic::AtomicBool::new(false),
            indents: Mutex::new(HashMap::new()),
            log: log.clone(),
            watchers: Mutex::new(Vec::new()),
            watchers_changed: std::sync::atomic::AtomicU64::new(0),
        });

        // Writer: owns stdin, so callers never block on the pipe. Until the
        // server answers `initialize` (the first message), only replies to
        // its requests go out; our other messages wait, in order (LSP).
        let gate = shared.clone();
        std::thread::Builder::new()
            .name("lsp-writer".into())
            .spawn(move || {
                let mut first = true;
                let mut held: std::collections::VecDeque<Value> = Default::default();
                let mut write = |msg: &Value| {
                    if trace() {
                        let m = msg.to_string();
                        eprintln!("lsp -> {}", &m[..m.len().min(300)]);
                    }
                    if gate.log.tracing() {
                        gate.log.push(LogKind::Sent, &msg.to_string());
                    }
                    write_message(&mut stdin, msg).is_ok()
                };
                loop {
                    // Polled only while holding messages for the answer;
                    // otherwise it sleeps until there's something to send.
                    let next = if held.is_empty() {
                        out_rx
                            .recv()
                            .map_err(|_| std::sync::mpsc::RecvTimeoutError::Disconnected)
                    } else {
                        out_rx.recv_timeout(std::time::Duration::from_millis(20))
                    };
                    let open = gate.answered.load(std::sync::atomic::Ordering::Acquire);
                    if open {
                        while let Some(m) = held.pop_front() {
                            if !write(&m) {
                                return;
                            }
                        }
                    }
                    let msg = match next {
                        Ok(m) => m,
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return,
                    };
                    let reply = msg.get("method").is_none();
                    if first || reply || (open && held.is_empty()) {
                        first = false;
                        if !write(&msg) {
                            return;
                        }
                    } else {
                        held.push_back(msg);
                    }
                }
            })?;

        // Reader: decodes messages, answers server requests, queues events.
        let reply = out.clone();
        let reader_shared = shared.clone();
        let config = settings.clone();
        let reaped = child.clone();
        std::thread::Builder::new()
            .name("lsp-reader".into())
            .spawn(move || {
                let mut r = BufReader::new(stdout);
                let mut titles: HashMap<String, String> = HashMap::new();
                loop {
                    let msg = match read_message(&mut r) {
                        Ok(Some(m)) => m,
                        _ => {
                            // All it wrote to stderr, then how it ended,
                            // logged before anyone hears it stopped.
                            if let Some(t) = stderr_reader {
                                let _ = t.join();
                            }
                            match &reaped {
                                Some(c) => reap(c, &reader_shared.log, Duration::from_secs(2)),
                                None => reader_shared.log.push(LogKind::Ide, "Stopped"),
                            }
                            let _ = events_tx.send(LspEvent::Exited);
                            (*wake)();
                            return;
                        }
                    };
                    if trace() {
                        let m = msg.to_string();
                        eprintln!("lsp <- {}", &m[..m.len().min(300)]);
                    }
                    if reader_shared.log.tracing() {
                        reader_shared.log.push(LogKind::Received, &msg.to_string());
                    }
                    let event = handle(&msg, &reader_shared, &reply, &config, &mut titles);
                    if let Some(e) = event {
                        if events_tx.send(e).is_err() {
                            return;
                        }
                        (*wake)();
                    }
                }
            })?;

        let client = Self {
            out,
            events,
            shared,
            child,
            root: root.to_path_buf(),
        };
        let root_uri = path_to_uri(root);
        let id = client.next_id(Pending::Initialize);
        client.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "initialize",
            "params": {
                "processId": std::process::id(),
                "rootUri": root_uri,
                "workspaceFolders": [{ "uri": root_uri, "name": root.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }],
                "initializationOptions": init_options.unwrap_or_else(|| settings.clone()),
                "capabilities": {
                    "window": { "workDoneProgress": true },
                    "workspace": {
                        "configuration": true,
                        // Commands' edits (D-519).
                        "applyEdit": true,
                        "executeCommand": { "dynamicRegistration": false },
                        "symbol": { "dynamicRegistration": false },
                        "diagnostics": { "refreshSupport": true },
                        "semanticTokens": { "refreshSupport": true },
                        "inlayHint": { "refreshSupport": true },
                        // Code actions' edits: versioned, across files,
                        // creating files; all or nothing.
                        // Renamed and moved files (D-248): the server's
                        // edits first (a module's `mod` line), then told.
                        "fileOperations": { "willRename": true, "didRename": true },
                        // Files watched for the server, where it wants
                        // that (D-1122).
                        "didChangeWatchedFiles": {
                            "dynamicRegistration": cmd.client_watches,
                            "relativePatternSupport": cmd.client_watches,
                        },
                        "workspaceEdit": {
                            "documentChanges": true,
                            "snippetEditSupport": true,
                            "resourceOperations": ["create"],
                            "failureHandling": "abort",
                        },
                    },
                    "general": { "positionEncodings": ["utf-16"] },
                    "textDocument": {
                        "synchronization": { "didSave": true },
                        // Snippets (tab stops) and label details; edits and
                        // docs come with the items (no resolve round trip).
                        "completion": {
                            "completionItem": {
                                "snippetSupport": true,
                                "labelDetailsSupport": true,
                                "documentationFormat": ["markdown", "plaintext"],
                                "insertReplaceSupport": false,
                                // Lets rust-analyzer offer auto-imports:
                                // their edits come with resolve.
                                "resolveSupport": { "properties": ["additionalTextEdits"] },
                            },
                            "contextSupport": true,
                        },
                        // Unused and deprecated code, and a page that
                        // explains the problem (D-598).
                        "publishDiagnostics": {
                            "versionSupport": true,
                            "tagSupport": { "valueSet": [1, 2] },
                            "codeDescriptionSupport": true,
                            // The places a problem involves (S21).
                            "relatedInformation": true,
                        },
                        // Pull diagnostics after each change; rust-analyzer
                        // doesn't push them for edits (D-068).
                        "diagnostic": { "dynamicRegistration": false },
                        "definition": { "linkSupport": true },
                        "hover": { "contentFormat": ["markdown", "plaintext"] },
                        "documentHighlight": { "dynamicRegistration": false },
                        "signatureHelp": {
                            "signatureInformation": {
                                "documentationFormat": ["markdown", "plaintext"],
                                "parameterInformation": { "labelOffsetSupport": true },
                                "activeParameterSupport": true,
                            },
                            "contextSupport": true,
                        },
                        // ⌥Enter. Edits come lazily, on resolve.
                        "codeAction": {
                            "codeActionLiteralSupport": {
                                "codeActionKind": { "valueSet": [
                                    "", "quickfix", "refactor", "refactor.extract",
                                    "refactor.inline", "refactor.rewrite", "source",
                                    "source.organizeImports",
                                ] },
                            },
                            "isPreferredSupport": true,
                            "disabledSupport": true,
                            "dataSupport": true,
                            "resolveSupport": { "properties": ["edit"] },
                        },
                        "rename": { "prepareSupport": true },
                        "formatting": { "dynamicRegistration": false },
                        "rangeFormatting": { "dynamicRegistration": false },
                        "inlayHint": { "dynamicRegistration": false },
                        "foldingRange": { "dynamicRegistration": false, "lineFoldingOnly": true },
                        "implementation": { "linkSupport": true },
                        "declaration": { "linkSupport": true },
                        "typeDefinition": { "linkSupport": true },
                        // Whole-document tokens, layered over tree-sitter
                        // (ADR 0005). We accept any type the server names,
                        // but list LSP's own: a server may keep its legend
                        // to the client's, and an empty list leaves
                        // TypeScript 7 with none at all.
                        "semanticTokens": {
                            "dynamicRegistration": false,
                            "requests": { "full": true },
                            "tokenTypes": SEMANTIC_TOKEN_TYPES,
                            "tokenModifiers": SEMANTIC_TOKEN_MODIFIERS,
                            "formats": ["relative"],
                            "overlappingTokenSupport": false,
                            "multilineTokenSupport": false,
                        },
                    },
                    // Snippet edits (D-600): where an extraction's new
                    // name is, for renaming it at once.
                    "experimental": {
                        "serverStatusNotification": true,
                        "snippetTextEdit": true,
                    },
                },
            },
        }));
        client.notify("initialized", json!({}));
        client.notify(
            "workspace/didChangeConfiguration",
            json!({ "settings": settings }),
        );
        Ok(client)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn next_id(&self, kind: Pending) -> RequestId {
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed);
        self.shared.pending.lock().unwrap().insert(id, kind);
        id
    }

    fn send(&self, msg: Value) {
        let _ = self.out.send(msg);
    }

    /// A notification; `Value::Null`: one without params (`exit`), sent
    /// with none, not `"params": null`, which strict servers refuse
    /// (D-371: TypeScript 7's).
    fn notify(&self, method: &str, params: Value) {
        let mut msg = json!({ "jsonrpc": "2.0", "method": method });
        if !params.is_null() {
            msg["params"] = params;
        }
        self.send(msg);
    }

    /// A server's own notification (not one of LSP's), e.g. which
    /// projects to load; queued after `initialized` when sent right after
    /// [`spawn_with`](Self::spawn_with) (D-456).
    pub fn send_notification(&self, method: &str, params: Value) {
        self.notify(method, params);
    }

    /// A document's indentation (D-520): `width` columns a level, with
    /// spaces or tabs. Set it before opening the document, and again when
    /// it changes.
    pub fn set_indent(&self, uri: &str, width: u32, spaces: bool) {
        self.shared
            .indents
            .lock()
            .unwrap()
            .insert(uri.to_string(), (width.max(1), spaces));
    }

    fn format_options(&self, uri: &str) -> Value {
        let (tab, spaces) = self
            .shared
            .indents
            .lock()
            .unwrap()
            .get(uri)
            .copied()
            .unwrap_or((4, true));
        json!({ "tabSize": tab, "insertSpaces": spaces })
    }

    pub fn did_open(&self, uri: &str, language: &str, version: i64, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({ "textDocument": { "uri": uri, "languageId": language, "version": version, "text": text } }),
        );
    }

    /// Incremental changes, in order (from `Buffer::take_changes`).
    pub fn did_change(&self, uri: &str, version: i64, changes: &[TextChange]) {
        let changes: Vec<Value> = changes
            .iter()
            .map(|c| {
                json!({
                    "range": { "start": position_json(c.start), "end": position_json(c.end) },
                    "text": c.text,
                })
            })
            .collect();
        self.notify(
            "textDocument/didChange",
            json!({ "textDocument": { "uri": uri, "version": version }, "contentChanges": changes }),
        );
    }

    /// Whether the server offers `provider` (e.g. `"inlayHintProvider"`;
    /// D-330): ask only for what it has, as one without answers each
    /// request with an error, and a caller that retries then asks again
    /// every frame. True until it has answered `initialize`.
    pub fn supports(&self, provider: &str) -> bool {
        self.shared
            .capabilities
            .lock()
            .unwrap()
            .as_ref()
            .is_none_or(|c| offers(&c[provider]))
    }

    /// Tells the server of files changed on disk that it asked to hear
    /// about (D-1122), from any thread: an install brings tens of
    /// thousands, matched off the UI thread.
    pub fn file_notifier(&self) -> FileNotifier {
        FileNotifier {
            shared: self.shared.clone(),
            out: self.out.clone(),
        }
    }

    /// Whether it has asked for any files to be watched for it.
    pub fn watches_files(&self) -> bool {
        !self.shared.watchers.lock().unwrap().is_empty()
    }

    /// The folders its watchers start from (`…/node_modules` for
    /// `…/node_modules/**/*`): where it wants changes even in folders
    /// the project excludes. Compare with [`path_within`].
    pub fn watched_folders(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self
            .shared
            .watchers
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(_, w)| w.base().map(Path::to_path_buf))
            .collect();
        v.sort();
        v.dedup();
        v
    }

    /// A count that changes whenever its watchers do.
    pub fn watchers_generation(&self) -> u64 {
        self.shared.watchers_changed.load(Ordering::Relaxed)
    }

    /// The server takes only whole documents: send them with
    /// [`did_change_full`](Self::did_change_full) (D-330). Known once it
    /// has answered `initialize`; changes before that go incrementally.
    pub fn wants_full_text(&self) -> bool {
        self.shared.full_sync.load(Ordering::Relaxed)
    }

    /// The characters that ask the server for completions as they're
    /// typed (`completionProvider.triggerCharacters`), once it has
    /// answered `initialize` (D-671).
    pub fn trigger_characters(&self) -> Vec<char> {
        self.shared
            .capabilities
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|c| {
                c["completionProvider"]["triggerCharacters"]
                    .as_array()
                    .cloned()
            })
            .unwrap_or_default()
            .iter()
            .filter_map(|t| t.as_str()?.chars().next())
            .collect()
    }

    /// The whole document, for a server that syncs no other way.
    pub fn did_change_full(&self, uri: &str, version: i64, text: &str) {
        self.notify(
            "textDocument/didChange",
            json!({ "textDocument": { "uri": uri, "version": version }, "contentChanges": [{ "text": text }] }),
        );
    }

    pub fn did_save(&self, uri: &str) {
        self.notify(
            "textDocument/didSave",
            json!({ "textDocument": { "uri": uri } }),
        );
    }

    pub fn did_close(&self, uri: &str) {
        self.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri } }),
        );
    }

    /// Ask for completions at `at` (line, UTF-16 column). The answer comes
    /// as [`LspEvent::Completion`] with this id.
    pub fn completion(&self, uri: &str, at: (u32, u32), trigger: Option<char>) -> RequestId {
        let id = self.next_id(Pending::Completion(Instant::now()));
        let context = match trigger {
            Some(c) => json!({ "triggerKind": 2, "triggerCharacter": c.to_string() }),
            None => json!({ "triggerKind": 1 }),
        };
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/completion",
            "params": { "textDocument": { "uri": uri }, "position": position_json(at), "context": context },
        }));
        id
    }

    /// Pull diagnostics for `uri` as of document `version` (LSP 3.17
    /// `textDocument/diagnostic`). Answered as [`LspEvent::Diagnostics`]
    /// with that version.
    pub fn pull_diagnostics(&self, uri: &str, version: i64) -> RequestId {
        let uri_index = self.uri_index(uri);
        let id = self.next_id(Pending::Diagnostics {
            uri_index,
            version,
            sent: Instant::now(),
        });
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/diagnostic",
            "params": { "textDocument": { "uri": uri } },
        }));
        id
    }

    /// Ask for `uri`'s semantic tokens as of document `version`. Answered
    /// as [`LspEvent::SemanticTokens`] with that version.
    pub fn semantic_tokens(&self, uri: &str, version: i64) -> RequestId {
        let uri_index = self.uri_index(uri);
        let id = self.next_id(Pending::SemanticTokens { uri_index, version });
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/semanticTokens/full",
            "params": { "textDocument": { "uri": uri } },
        }));
        id
    }

    /// Inlay hints between `start` and `end` (line, UTF-16 column; inside
    /// the document: rust-analyzer refuses positions past its end) of
    /// `uri` at document `version`. Answered as [`LspEvent::InlayHints`]
    /// with `lines` = (start line, end line).
    pub fn inlay_hints(
        &self,
        uri: &str,
        version: i64,
        start: (u32, u32),
        end: (u32, u32),
    ) -> RequestId {
        let uri_index = self.uri_index(uri);
        let lines = (start.0, end.0);
        let id = self.next_id(Pending::InlayHints {
            uri_index,
            version,
            lines,
        });
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/inlayHint",
            "params": {
                "textDocument": { "uri": uri },
                "range": { "start": position_json(start), "end": position_json(end) },
            },
        }));
        id
    }

    /// What folds in `uri` (`textDocument/foldingRange`), answered as
    /// [`LspEvent::FoldingRanges`] for `version`.
    pub fn folding_ranges(&self, uri: &str, version: i64) -> RequestId {
        let uri_index = self.uri_index(uri);
        let id = self.next_id(Pending::FoldingRanges { uri_index, version });
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/foldingRange",
            "params": { "textDocument": { "uri": uri } },
        }));
        id
    }

    /// The signature of the call around `at` (line, UTF-16 column), with
    /// its current parameter. `trigger` is the character just typed (`(`
    /// or `,`), if that's why. Answered as [`LspEvent::SignatureHelp`].
    pub fn signature_help(
        &self,
        uri: &str,
        at: (u32, u32),
        trigger: Option<char>,
        retrigger: bool,
    ) -> RequestId {
        let id = self.next_id(Pending::SignatureHelp);
        let context = match trigger {
            Some(c) => {
                json!({ "triggerKind": 2, "triggerCharacter": c.to_string(), "isRetrigger": retrigger })
            }
            None => {
                json!({ "triggerKind": if retrigger { 3 } else { 1 }, "isRetrigger": retrigger })
            }
        };
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/signatureHelp",
            "params": { "textDocument": { "uri": uri }, "position": position_json(at), "context": context },
        }));
        id
    }

    /// Documentation and type for the symbol at `at` (line, UTF-16
    /// column). Answered as [`LspEvent::Hover`] with this id.
    /// Code actions for `range` (UTF-16 positions) of `uri`, with the
    /// problems there as context. Answered as [`LspEvent::CodeActions`].
    pub fn code_actions(
        &self,
        uri: &str,
        range: ((u32, u32), (u32, u32)),
        diagnostics: &[Diagnostic],
    ) -> RequestId {
        let id = self.next_id(Pending::CodeActions);
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/codeAction",
            "params": {
                "textDocument": { "uri": uri },
                "range": { "start": position_json(range.0), "end": position_json(range.1) },
                "context": {
                    "diagnostics": diagnostics.iter().map(diagnostic_json).collect::<Vec<_>>(),
                    "triggerKind": 1,
                },
            },
        }));
        id
    }

    /// Code actions of the kinds `only` (LSP's filter: `source.fixAll`
    /// takes `source.fixAll.eslint` too) over `range`, with no problems
    /// given: a linter's Fix All (D-910). Answered as
    /// [`LspEvent::CodeActions`].
    pub fn code_actions_only(
        &self,
        uri: &str,
        range: ((u32, u32), (u32, u32)),
        only: &[&str],
    ) -> RequestId {
        let id = self.next_id(Pending::CodeActions);
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/codeAction",
            "params": {
                "textDocument": { "uri": uri },
                "range": { "start": position_json(range.0), "end": position_json(range.1) },
                "context": { "diagnostics": [], "only": only, "triggerKind": 1 },
            },
        }));
        id
    }

    /// What can be renamed at `at`. Answered as
    /// [`LspEvent::PrepareRename`] (or `RequestFailed` with the server's
    /// reason).
    pub fn prepare_rename(&self, uri: &str, at: (u32, u32)) -> RequestId {
        let id = self.next_id(Pending::PrepareRename);
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/prepareRename",
            "params": { "textDocument": { "uri": uri }, "position": position_json(at) },
        }));
        id
    }

    /// Rename the symbol at `at` to `new_name` everywhere. Answered as
    /// [`LspEvent::Renamed`] (or `RequestFailed`, e.g. an invalid name).
    pub fn rename(&self, uri: &str, at: (u32, u32), new_name: &str) -> RequestId {
        let id = self.next_id(Pending::Rename);
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/rename",
            "params": {
                "textDocument": { "uri": uri },
                "position": position_json(at),
                "newName": new_name,
            },
        }));
        id
    }

    /// Whether the server wants [`Self::will_rename_files`] (D-248).
    pub fn handles_will_rename(&self) -> bool {
        self.shared.will_rename.load(Ordering::Relaxed)
    }

    /// Files (or folders) about to move, as (old, new) URIs: the server
    /// answers with edits to make first ([`LspEvent::WillRenameFiles`]).
    pub fn will_rename_files(&self, files: &[(String, String)]) -> RequestId {
        let id = self.next_id(Pending::WillRenameFiles);
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "workspace/willRenameFiles",
            "params": { "files": rename_files_json(files) },
        }));
        id
    }

    /// Files (or folders) moved, as (old, new) URIs.
    pub fn did_rename_files(&self, files: &[(String, String)]) {
        self.notify(
            "workspace/didRenameFiles",
            json!({ "files": rename_files_json(files) }),
        );
    }

    /// Files created and deleted on disk, by URI (D-248): a move's, so
    /// the server sees the new files before the edits that name them.
    pub fn did_change_watched_files(&self, created: &[String], deleted: &[String]) {
        let change = |uri: &String, kind: u8| json!({ "uri": uri, "type": kind });
        let changes: Vec<Value> = created
            .iter()
            .map(|u| change(u, 1))
            .chain(deleted.iter().map(|u| change(u, 3)))
            .collect();
        self.notify(
            "workspace/didChangeWatchedFiles",
            json!({ "changes": changes }),
        );
    }

    /// Files changed on disk (D-478, D-1122), by URI: created, changed or
    /// deleted. For a server that doesn't watch the disk itself.
    pub fn did_change_files(&self, changes: &[(String, DiskChange)]) {
        self.notify(
            "workspace/didChangeWatchedFiles",
            file_changes_json(changes),
        );
    }

    /// Reformat the document, or just `range` (lines and UTF-16 columns)
    /// if given. Answered as [`LspEvent::Formatted`].
    pub fn formatting(&self, uri: &str, range: Option<((u32, u32), (u32, u32))>) -> RequestId {
        let id = self.next_id(Pending::Formatting);
        let options = self.format_options(uri);
        let (method, params) = match range {
            Some((a, b)) => (
                "textDocument/rangeFormatting",
                json!({
                    "textDocument": { "uri": uri },
                    "range": { "start": position_json(a), "end": position_json(b) },
                    "options": options,
                }),
            ),
            None => (
                "textDocument/formatting",
                json!({ "textDocument": { "uri": uri }, "options": options }),
            ),
        };
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    /// Fill in a code action's edit (`CodeAction::raw`). Answered as
    /// [`LspEvent::CodeActionResolved`].
    pub fn resolve_code_action(&self, action: &Value) -> RequestId {
        let id = self.next_id(Pending::ResolveCodeAction);
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "codeAction/resolve", "params": action,
        }));
        id
    }

    /// Run a code action's command (`{ command, arguments }`); its edits
    /// come as [`LspEvent::ApplyEdit`] (D-519).
    pub fn execute_command(&self, command: &Value) -> RequestId {
        let id = self.next_id(Pending::ExecuteCommand);
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "workspace/executeCommand",
            "params": {
                "command": command["command"],
                "arguments": command.get("arguments").cloned().unwrap_or_else(|| json!([])),
            },
        }));
        id
    }

    pub fn hover(&self, uri: &str, at: (u32, u32)) -> RequestId {
        let id = self.next_id(Pending::Hover);
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/hover",
            "params": { "textDocument": { "uri": uri }, "position": position_json(at) },
        }));
        id
    }

    /// Any request (D-595): a server's own extension a language asks for
    /// (rust-analyzer's `expandMacro`), or a standard one whose whole
    /// answer is wanted. Answered as [`LspEvent::Answered`] with this id.
    pub fn request(&self, method: &str, params: Value) -> RequestId {
        let id = self.next_id(Pending::Request);
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    /// The uses of the symbol at `at` (line, UTF-16 column) in the
    /// document (D-586). Answered as [`LspEvent::DocumentHighlights`]
    /// with this id.
    pub fn document_highlight(&self, uri: &str, at: (u32, u32)) -> RequestId {
        let id = self.next_id(Pending::DocumentHighlight);
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "textDocument/documentHighlight",
            "params": { "textDocument": { "uri": uri }, "position": position_json(at) },
        }));
        id
    }

    /// Fill in an item's lazy parts (`CompletionItem::resolve`). Answered
    /// as [`LspEvent::CompletionResolved`] with this id.
    pub fn resolve_completion(&self, item: &Value) -> RequestId {
        let id = self.next_id(Pending::Resolve);
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "completionItem/resolve", "params": item,
        }));
        id
    }

    /// Where the symbol at `at` (line, UTF-16 column) is defined, or
    /// implemented, or its type defined. Answered as
    /// [`LspEvent::Locations`] with this id.
    pub fn goto(&self, kind: Goto, uri: &str, at: (u32, u32)) -> RequestId {
        let method = match kind {
            Goto::Definition => "textDocument/definition",
            Goto::Implementation => "textDocument/implementation",
            Goto::TypeDefinition => "textDocument/typeDefinition",
            Goto::Declaration => "textDocument/declaration",
            Goto::References => "textDocument/references",
        };
        let id = self.next_id(Pending::Locations(Instant::now()));
        let mut params = json!({ "textDocument": { "uri": uri }, "position": position_json(at) });
        if kind == Goto::References {
            params["context"] = json!({ "includeDeclaration": false });
        }
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    /// Search the workspace's symbols by name (`workspace/symbol`).
    /// Answered as [`LspEvent::WorkspaceSymbols`] with this id.
    pub fn workspace_symbols(&self, query: &str) -> RequestId {
        self.workspace_symbols_with(query, None)
    }

    /// `workspace/symbol` with more parameters merged in (a server's own,
    /// such as one asking for libraries' symbols too; D-904).
    pub fn workspace_symbols_with(&self, query: &str, extra: Option<&Value>) -> RequestId {
        let id = self.next_id(Pending::WorkspaceSymbols(Instant::now()));
        let mut params = json!({ "query": query });
        if let (Some(Value::Object(more)), Some(p)) = (extra, params.as_object_mut()) {
            for (k, v) in more {
                p.insert(k.clone(), v.clone());
            }
        }
        self.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "workspace/symbol",
            "params": params,
        }));
        id
    }

    fn uri_index(&self, uri: &str) -> usize {
        let mut uris = self.shared.uris.lock().unwrap();
        match uris.iter().position(|u| u == uri) {
            Some(i) => i,
            None => {
                uris.push(uri.to_string());
                uris.len() - 1
            }
        }
    }

    /// Cancel a request; its result, if it still arrives, is dropped.
    pub fn cancel(&self, id: RequestId) {
        if self.shared.pending.lock().unwrap().remove(&id).is_some() {
            self.notify("$/cancelRequest", json!({ "id": id }));
        }
    }

    /// Events queued since the last call (never blocks).
    pub fn events(&self) -> Vec<LspEvent> {
        self.events.try_iter().collect()
    }

    /// The server process id (for memory reporting); `None` for one in
    /// process (D-671).
    pub fn pid(&self) -> Option<u32> {
        let c = self
            .child
            .as_ref()?
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        c.as_ref().map(Child::id)
    }

    /// Its log (D-1120).
    pub fn log(&self) -> &ServerLog {
        &self.shared.log
    }

    /// Ask the server to shut down and exit (doesn't wait).
    pub fn shutdown(&self) {
        let id = self.next_id(Pending::Ignore);
        // No params (LSP's `void`): not `"params": null` (D-371).
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": "shutdown" }));
        self.notify("exit", Value::Null);
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        self.shutdown();
        // In process: it ends on `exit`, or when its input closes as the
        // writer thread ends with the client (D-671).
        let Some(child) = self.child.as_ref() else {
            return;
        };
        // Still running (not one that died and was reaped): say so.
        if child.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            self.shared.log.push(LogKind::Ide, "Stopping");
        }
        // Give it a moment to exit cleanly; never hang the UI on it.
        reap(child, &self.shared.log, Duration::from_millis(500));
        let mut c = child.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut p) = c.take() {
            let _ = p.kill();
            let _ = p.wait();
            self.shared
                .log
                .push(LogKind::Ide, "It didn't exit when asked: it was killed");
        }
    }
}

/// Wait up to `wait` for `child` to end; log how it did (D-1120). The
/// lock is held a moment at a time: the reader and `Drop` both reap,
/// and whichever sees it end logs it.
fn reap(child: &Mutex<Option<Child>>, log: &ServerLog, wait: Duration) {
    let deadline = Instant::now() + wait;
    loop {
        {
            let mut c = child.lock().unwrap_or_else(|e| e.into_inner());
            let Some(p) = c.as_mut() else { return };
            if let Ok(Some(status)) = p.try_wait() {
                *c = None;
                let how = log::describe_exit(status);
                if status.success() {
                    log.push(LogKind::Ide, &format!("Exited ({how})"));
                } else {
                    log.error(&format!("Exited ({how})"));
                }
                return;
            }
        }
        if Instant::now() >= deadline {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A capability's value offers it: present, and not `false`.
fn offers(v: &Value) -> bool {
    !v.is_null() && *v != Value::Bool(false)
}

/// Whether `capabilities` ask for whole documents on change:
/// `textDocumentSync` 1 (Full), as a number or `{ change: 1 }`.
fn full_sync(capabilities: &Value) -> bool {
    let sync = &capabilities["textDocumentSync"];
    sync.as_i64().or_else(|| sync["change"].as_i64()) == Some(1)
}

/// The answer to `workspace/configuration`: each item's `section` from
/// `config` (a top-level key, else a dotted path), or the whole of it when
/// the section names none of it (rust-analyzer asks for `rust-analyzer`
/// and is given its settings unwrapped; D-329).
#[cfg(test)]
fn configuration_answer(config: &Value, params: &Value) -> Value {
    configuration_answer_with(config, params, &HashMap::new())
}

/// [`configuration_answer`], with documents' indentation for a section
/// `formattingOptions` scoped to one (D-520): servers that format edits
/// they make (refactorings) ask so.
fn configuration_answer_with(
    config: &Value,
    params: &Value,
    indents: &HashMap<String, (u32, bool)>,
) -> Value {
    let items = params["items"].as_array().cloned().unwrap_or_default();
    let one = |item: &Value| match item["section"].as_str() {
        Some("formattingOptions")
            if let Some((tab, spaces)) = item["scopeUri"].as_str().and_then(|u| indents.get(u)) =>
        {
            let mut v = config
                .get("formattingOptions")
                .filter(|v| v.is_object())
                .cloned()
                .unwrap_or_else(|| json!({}));
            v["tabSize"] = json!(tab);
            v["insertSpaces"] = json!(spaces);
            v
        }
        Some(sec) if config.get(sec).is_some() => config[sec].clone(),
        Some(sec) if config.is_object() && sec.contains('.') => config
            .pointer(&format!("/{}", sec.replace('.', "/")))
            .cloned()
            .unwrap_or(Value::Null),
        _ => config.clone(),
    };
    if items.is_empty() {
        Value::Array(vec![config.clone()])
    } else {
        Value::Array(items.iter().map(one).collect())
    }
}

/// Decode one incoming message (reader thread).
fn handle(
    msg: &Value,
    shared: &Shared,
    reply: &Sender<Value>,
    config: &Value,
    titles: &mut HashMap<String, String>,
) -> Option<LspEvent> {
    let method = msg.get("method").and_then(Value::as_str);
    let id = msg.get("id");
    match (method, id) {
        // A request from the server: answer it.
        (Some(method), Some(id)) => {
            // A language's own answer, off the reader thread.
            if let Some(handler) = client_request(method) {
                let (params, id, reply) = (msg["params"].clone(), id.clone(), reply.clone());
                let _ = std::thread::Builder::new()
                    .name("lsp-client-request".into())
                    .spawn(move || {
                        let answer = match handler(&params) {
                            Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                            Err(message) => json!({
                                "jsonrpc": "2.0",
                                "id": id,
                                "error": { "code": -32603, "message": message },
                            }),
                        };
                        let _ = reply.send(answer);
                    });
                return None;
            }
            if method == "window/showMessageRequest" {
                let level = msg["params"]["type"].as_u64().unwrap_or(3).clamp(1, 5) as u8;
                let text = msg["params"]["message"].as_str().unwrap_or("");
                shared.log.push(LogKind::Message(level), text);
                let _ = reply.send(json!({ "jsonrpc": "2.0", "id": id.clone(), "result": null }));
                return Some(LspEvent::Message {
                    level,
                    text: text.to_string(),
                });
            }
            match method {
                "client/registerCapability" => register_watchers(shared, &msg["params"]),
                "client/unregisterCapability" => unregister_watchers(shared, &msg["params"]),
                _ => {}
            }
            let result = match method {
                // Each item's section from the settings when they have it
                // (`yaml`, `http`; D-329), else the settings whole (a
                // server whose settings are its own, rust-analyzer).
                "workspace/configuration" => configuration_answer_with(
                    config,
                    &msg["params"],
                    &shared.indents.lock().unwrap(),
                ),
                "workspace/applyEdit" => json!({ "applied": true }),
                _ => Value::Null,
            };
            let _ = reply.send(json!({ "jsonrpc": "2.0", "id": id.clone(), "result": result }));
            match method {
                "workspace/diagnostic/refresh" => Some(LspEvent::DiagnosticsRefresh),
                "workspace/semanticTokens/refresh" => Some(LspEvent::SemanticTokensRefresh),
                "workspace/inlayHint/refresh" => Some(LspEvent::InlayHintsRefresh),
                "workspace/applyEdit" => Some(LspEvent::ApplyEdit {
                    edit: workspace_edit(&msg["params"]["edit"]),
                }),
                // A server's own request to start renaming at a place
                // (`_<server>.rename` with a document and position, after a
                // refactoring that names something; D-520).
                m if m.starts_with('_') && m.ends_with(".rename") => {
                    let p = &msg["params"];
                    Some(LspEvent::RenameAt {
                        uri: p["textDocument"]["uri"].as_str()?.to_string(),
                        at: (
                            p["position"]["line"].as_u64()? as u32,
                            p["position"]["character"].as_u64()? as u32,
                        ),
                    })
                }
                _ => None,
            }
        }
        // A notification.
        (Some(method), None) => {
            let p = &msg["params"];
            match method {
                "textDocument/publishDiagnostics" => Some(LspEvent::Diagnostics {
                    uri: p["uri"].as_str().unwrap_or("").to_string(),
                    version: p["version"].as_i64(),
                    items: p["diagnostics"]
                        .as_array()
                        .map_or_else(Vec::new, |d| d.iter().map(diagnostic).collect()),
                    pulled: false,
                }),
                // Its log (D-1120); what it shows the user, a notice too.
                "window/logMessage" | "window/showMessage" => {
                    let level = p["type"].as_u64().unwrap_or(4).clamp(1, 5) as u8;
                    let text = p["message"].as_str().unwrap_or("");
                    shared.log.push(LogKind::Message(level), text);
                    (method == "window/showMessage").then(|| LspEvent::Message {
                        level,
                        text: text.to_string(),
                    })
                }
                "experimental/serverStatus" => Some(LspEvent::Status {
                    quiescent: p["quiescent"].as_bool().unwrap_or(false),
                    message: p["message"].as_str().map(str::to_string),
                }),
                "$/progress" => {
                    let token = p["token"].to_string();
                    let v = &p["value"];
                    let kind = v["kind"].as_str().unwrap_or("");
                    if kind == "begin" {
                        titles.insert(token.clone(), v["title"].as_str().unwrap_or("").to_string());
                    }
                    let title = titles.get(&token).cloned().unwrap_or_default();
                    if kind == "end" {
                        titles.remove(&token);
                    }
                    Some(LspEvent::Progress {
                        token,
                        title,
                        message: v["message"].as_str().map(str::to_string),
                        percentage: v["percentage"].as_u64().map(|p| p as u32),
                        done: kind == "end",
                    })
                }
                _ => None,
            }
        }
        // A response to one of our requests.
        (None, Some(id)) => {
            let id = id.as_i64()?;
            let kind = shared.pending.lock().unwrap().remove(&id)?; // cancelled: drop
            if matches!(kind, Pending::Initialize) {
                shared
                    .answered
                    .store(true, std::sync::atomic::Ordering::Release);
            }
            if let Some(e) = msg.get("error") {
                if matches!(kind, Pending::Initialize) {
                    return Some(LspEvent::InitializeFailed {
                        message: e["message"].as_str().unwrap_or("error").to_string(),
                    });
                }
                return Some(LspEvent::RequestFailed {
                    id,
                    message: e["message"].as_str().unwrap_or("error").to_string(),
                });
            }
            let result = &msg["result"];
            match kind {
                Pending::Initialize => {
                    let info = &result["serverInfo"];
                    let legend = &result["capabilities"]["semanticTokensProvider"]["legend"];
                    let names = |v: &Value| -> Vec<String> {
                        v.as_array().map_or_else(Vec::new, |a| {
                            a.iter()
                                .map(|s| s.as_str().unwrap_or("").to_string())
                                .collect()
                        })
                    };
                    shared
                        .full_sync
                        .store(full_sync(&result["capabilities"]), Ordering::Relaxed);
                    *shared.capabilities.lock().unwrap() = Some(result["capabilities"].clone());
                    shared.will_rename.store(
                        result["capabilities"]["workspace"]["fileOperations"]["willRename"]
                            .is_object(),
                        Ordering::Relaxed,
                    );
                    let semantic_legend = legend.is_object().then(|| SemanticLegend {
                        types: names(&legend["tokenTypes"]),
                        modifiers: names(&legend["tokenModifiers"]),
                    });
                    Some(LspEvent::Initialized {
                        semantic_legend,
                        server: format!(
                            "{} {}",
                            info["name"].as_str().unwrap_or("server"),
                            info["version"].as_str().unwrap_or("")
                        )
                        .trim()
                        .to_string(),
                    })
                }
                Pending::Diagnostics {
                    uri_index,
                    version,
                    sent,
                } => {
                    let _ = sent;
                    let uri = shared
                        .uris
                        .lock()
                        .unwrap()
                        .get(uri_index)
                        .cloned()
                        .unwrap_or_default();
                    // `kind: "unchanged"` reports carry no items.
                    let items = result["items"].as_array()?;
                    Some(LspEvent::Diagnostics {
                        uri,
                        version: Some(version),
                        items: items.iter().map(diagnostic).collect(),
                        pulled: true,
                    })
                }
                Pending::SemanticTokens { uri_index, version } => {
                    let uri = shared
                        .uris
                        .lock()
                        .unwrap()
                        .get(uri_index)
                        .cloned()
                        .unwrap_or_default();
                    let data: Vec<u64> = result["data"]
                        .as_array()?
                        .iter()
                        .map(|n| n.as_u64().unwrap_or(0))
                        .collect();
                    Some(LspEvent::SemanticTokens {
                        uri,
                        version,
                        tokens: decode_semantic_tokens(&data),
                    })
                }
                Pending::SignatureHelp => Some(LspEvent::SignatureHelp {
                    id,
                    signatures: signatures(result),
                }),
                Pending::CodeActions => Some(LspEvent::CodeActions {
                    id,
                    actions: result
                        .as_array()
                        .map_or_else(Vec::new, |a| a.iter().filter_map(code_action).collect()),
                }),
                Pending::ResolveCodeAction => Some(LspEvent::CodeActionResolved {
                    id,
                    action: code_action(result),
                }),
                Pending::ExecuteCommand => None,
                Pending::Request => Some(LspEvent::Answered {
                    id,
                    result: result.clone(),
                }),
                // `Range`, `{ range, placeholder }`, `{ defaultBehavior }`
                // or null.
                Pending::InlayHints {
                    uri_index,
                    version,
                    lines,
                } => {
                    let uri = shared
                        .uris
                        .lock()
                        .unwrap()
                        .get(uri_index)
                        .cloned()
                        .unwrap_or_default();
                    Some(LspEvent::InlayHints {
                        uri,
                        version,
                        lines,
                        hints: inlay_hints(result),
                    })
                }
                Pending::FoldingRanges { uri_index, version } => {
                    let uri = shared
                        .uris
                        .lock()
                        .unwrap()
                        .get(uri_index)
                        .cloned()
                        .unwrap_or_default();
                    Some(LspEvent::FoldingRanges {
                        uri,
                        version,
                        ranges: folding_ranges(result),
                        kinds: folding_ranges_with_kinds(result)
                            .into_iter()
                            .filter_map(|(a, b, k)| Some((a, b, k?)))
                            .collect(),
                    })
                }
                Pending::PrepareRename => Some(LspEvent::PrepareRename {
                    id,
                    range: if result.get("start").is_some() {
                        Some(range(result))
                    } else {
                        result.get("range").map(range)
                    },
                    placeholder: result["placeholder"].as_str().map(str::to_string),
                }),
                Pending::Formatting => Some(LspEvent::Formatted {
                    id,
                    edits: result.as_array().map_or_else(Vec::new, |a| {
                        a.iter()
                            .map(|e| {
                                (
                                    range(&e["range"]),
                                    e["newText"].as_str().unwrap_or("").to_string(),
                                )
                            })
                            .collect()
                    }),
                }),
                Pending::Rename => Some(LspEvent::Renamed {
                    id,
                    edit: result.is_object().then(|| workspace_edit(result)),
                }),
                Pending::WillRenameFiles => Some(LspEvent::WillRenameFiles {
                    id,
                    edit: result.is_object().then(|| workspace_edit(result)),
                }),
                // Kind 3 is Write; 1 (Text) and 2 (Read) read.
                Pending::DocumentHighlight => Some(LspEvent::DocumentHighlights {
                    id,
                    highlights: result.as_array().map_or_else(Vec::new, |a| {
                        a.iter()
                            .map(|h| (range(&h["range"]), h["kind"].as_u64() == Some(3)))
                            .collect()
                    }),
                }),
                Pending::Hover => Some(LspEvent::Hover {
                    id,
                    markdown: hover_markdown(&result["contents"]),
                    range: result.get("range").map(range),
                }),
                Pending::Resolve => Some(LspEvent::CompletionResolved {
                    id,
                    detail: result["detail"].as_str().map(str::to_string),
                    documentation: documentation_text(&result["documentation"]),
                    additional: result["additionalTextEdits"].as_array().map_or_else(
                        Vec::new,
                        |a| {
                            a.iter()
                                .map(|e| {
                                    (
                                        range(&e["range"]),
                                        e["newText"].as_str().unwrap_or("").to_string(),
                                    )
                                })
                                .collect()
                        },
                    ),
                }),
                Pending::Locations(sent) => Some(LspEvent::Locations {
                    id,
                    locations: locations(result),
                    ms: sent.elapsed().as_secs_f32() * 1000.0,
                }),
                Pending::WorkspaceSymbols(sent) => Some(LspEvent::WorkspaceSymbols {
                    id,
                    symbols: result.as_array().map_or_else(Vec::new, |a| {
                        a.iter().filter_map(workspace_symbol).collect()
                    }),
                    ms: sent.elapsed().as_secs_f32() * 1000.0,
                }),
                Pending::Completion(sent) => Some(LspEvent::Completion {
                    id,
                    items: completion_items(result),
                    ms: sent.elapsed().as_secs_f32() * 1000.0,
                }),
                Pending::Ignore => None,
            }
        }
        _ => None,
    }
}

/// A hover's `contents` as Markdown: `MarkupContent`, a `MarkedString`
/// (`{language, value}` becomes a code block), or a list of them.
pub fn hover_markdown(v: &Value) -> Option<String> {
    let one = |v: &Value| -> Option<String> {
        match v {
            Value::String(s) => Some(s.clone()),
            Value::Object(o) => {
                let value = o.get("value")?.as_str()?;
                Some(match o.get("language").and_then(Value::as_str) {
                    Some(lang) => format!("```{lang}\n{value}\n```"),
                    None => value.to_string(),
                })
            }
            _ => None,
        }
    };
    let text = match v {
        Value::Array(a) => a.iter().filter_map(one).collect::<Vec<_>>().join("\n\n"),
        _ => one(v)?,
    };
    (!text.trim().is_empty()).then_some(text)
}

/// A `Location`, `Location[]` or `LocationLink[]` result (links point at
/// their target's name: `targetSelectionRange`).
pub fn locations(v: &Value) -> Vec<Location> {
    let one = |v: &Value| -> Option<Location> {
        let (uri, range) = match v.get("targetUri") {
            Some(uri) => (uri, &v["targetSelectionRange"]),
            None => (&v["uri"], &v["range"]),
        };
        Some(Location {
            uri: uri.as_str()?.to_string(),
            range: Range {
                start: position(&range["start"]),
                end: position(&range["end"]),
            },
        })
    };
    match v {
        Value::Array(a) => a.iter().filter_map(one).collect(),
        Value::Object(_) => one(v).into_iter().collect(),
        _ => Vec::new(),
    }
}

fn workspace_symbol(v: &Value) -> Option<WorkspaceSymbol> {
    let location = &v["location"];
    Some(WorkspaceSymbol {
        name: v["name"].as_str()?.to_string(),
        kind: v["kind"].as_u64().unwrap_or(0) as u32,
        container: v["containerName"]
            .as_str()
            .filter(|c| !c.is_empty())
            .map(str::to_string),
        uri: location["uri"].as_str()?.to_string(),
        range: location.get("range").map(|r| Range {
            start: position(&r["start"]),
            end: position(&r["end"]),
        }),
    })
}

/// Whether `command` can be run (`command --version` succeeds).
pub fn available(command: &str) -> bool {
    Command::new(command)
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests;

pub mod log;
mod watch;

pub use watch::{DiskChange, path_within};
