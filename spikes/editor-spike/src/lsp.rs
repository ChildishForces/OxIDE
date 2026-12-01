//! rust-analyzer over LSP as the editor's analysis backend (D-065, D-068).
//!
//! Everything here runs on the UI thread but never waits: `oxide_lsp`
//! queues messages and delivers results as events, with the host's
//! `Waker` nudging the UI thread when some arrive.
//!
//! - **Sync:** the buffer records its edits; each frame with a new version
//!   sends them as one incremental `didChange`, then pulls diagnostics.
//! - **Diagnostics** are applied only if they're for the version on screen
//!   (older ones would land on the wrong text; the editor already shifts
//!   its squiggles with edits until fresh ones arrive).
//! - **Completion** is requested after typing an identifier character or
//!   `.`/`::`; a newer request cancels the older one, and an answer is
//!   used only if the caret is still where it was asked for.

use std::path::{Path, PathBuf};
use std::time::Instant;

use oxide_editor::{EditorDiagnostic, EditorView};
use oxide_lsp::{LspClient, LspEvent, RequestId, Severity, path_to_uri};
use oxide_ui::Waker;
use oxide_ui::kit::{WidgetId, WidgetTree};
use serde_json::json;

use crate::Completion;

/// `OXIDE_LOG_LSP=1`: log readiness, diagnostics and completions.
fn log_on() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDE_LOG_LSP").is_some())
}

pub struct LspMode {
    root: PathBuf,
    path: PathBuf,
    uri: String,
    client: Option<LspClient>,
    /// Buffer version last sent, and the LSP document version for it.
    sent_version: u64,
    doc_version: i64,
    pull: Option<RequestId>,
    /// The outstanding completion: id, prefix start (char), caret (char)
    /// and buffer version it was asked for.
    completion: Option<(RequestId, usize, usize, u64)>,
    pub server: String,
    pub progress: Option<String>,
    pub quiescent: bool,
    pub problems: (usize, usize),
    pub completion_ms: Option<f32>,
    pub diagnostics_ms: Option<f32>,
    pull_sent: Option<Instant>,
    started: Instant,
    pub ready_after: Option<f32>,
}

/// Use rust-analyzer for `path` if it's inside a Cargo workspace and the
/// server is installed.
pub fn detect(path: &Path) -> Option<LspMode> {
    let path = std::fs::canonicalize(path).ok()?;
    let root = oxide_lang_rust::workspace_root(&path)?;
    if !oxide_lsp::available("rust-analyzer") {
        eprintln!("rust-analyzer not found: using the demo analysis");
        return None;
    }
    Some(LspMode {
        uri: path_to_uri(&path),
        root,
        path,
        client: None,
        sent_version: 0,
        doc_version: 0,
        pull: None,
        completion: None,
        server: "rust-analyzer".into(),
        progress: Some("starting".into()),
        quiescent: false,
        problems: (0, 0),
        completion_ms: None,
        diagnostics_ms: None,
        pull_sent: None,
        started: Instant::now(),
        ready_after: None,
    })
}

impl LspMode {
    pub fn root_display(&self) -> String {
        self.root.display().to_string()
    }

    /// Start the server (first frame, once a `Waker` exists).
    pub fn start(&mut self, editor: &mut EditorView, waker: Waker) {
        let settings = json!({
            "cachePriming": { "enable": true },
            // Native diagnostics only for now; `cargo check` on save later.
            "checkOnSave": false,
            "diagnostics": { "experimental": { "enable": false } },
        });
        match LspClient::spawn("rust-analyzer", &self.root, settings, move || waker.wake()) {
            Ok(client) => {
                editor.buffer.track_changes();
                client.did_open(&self.uri, "rust", 0, &editor.buffer.text());
                self.sent_version = editor.buffer.version();
                self.started = Instant::now();
                self.client = Some(client);
            }
            Err(e) => self.progress = Some(format!("couldn't start: {e}")),
        }
        let _ = &self.path;
    }

    /// Each frame: send edits, then (re)request completion if typing.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        editor_id: WidgetId,
        completion: &mut Completion,
    ) {
        let Some(client) = &self.client else { return };
        let editor = tree.get_mut_quiet::<EditorView>(editor_id).unwrap();
        if editor.buffer.version() != self.sent_version {
            let changes = editor.buffer.take_changes();
            self.sent_version = editor.buffer.version();
            self.doc_version += 1;
            client.did_change(&self.uri, self.doc_version, &changes);
            self.pull_diagnostics();
        }
        // Completion: after typing an identifier char, `.` or `::`.
        let Some(typed) = completion.changed(tree, editor_id) else {
            return;
        };
        let client = self.client.as_ref().unwrap();
        if let Some((id, ..)) = self.completion.take() {
            client.cancel(id);
        }
        if !typed {
            return;
        }
        let editor = tree.get_mut_quiet::<EditorView>(editor_id).unwrap();
        let caret = editor.buffer.caret();
        let before = |n: usize| -> String {
            let from = caret.saturating_sub(n);
            editor.buffer.rope().slice(from..caret).to_string()
        };
        let (start, trigger) = match editor.word_before_caret() {
            Some((start, _)) => (start, None),
            None if before(1) == "." => (caret, Some('.')),
            None if before(2) == "::" => (caret, Some(':')),
            None => {
                completion.close(tree);
                return;
            }
        };
        let at = editor.buffer.utf16_position(caret);
        let id = client.completion(&self.uri, at, trigger);
        self.completion = Some((id, start, caret, editor.buffer.version()));
    }

    fn pull_diagnostics(&mut self) {
        let Some(client) = &self.client else { return };
        if let Some(id) = self.pull.take() {
            client.cancel(id);
        }
        self.pull = Some(client.pull_diagnostics(&self.uri, self.doc_version));
        self.pull_sent = Some(Instant::now());
    }

    /// Drain events (called on wake). Returns true if anything changed.
    pub fn wake(
        &mut self,
        tree: &mut WidgetTree,
        editor_id: WidgetId,
        completion: &mut Completion,
    ) {
        let Some(client) = &self.client else { return };
        for event in client.events() {
            match event {
                LspEvent::Initialized { server, .. } => self.server = server,
                LspEvent::Progress {
                    title,
                    message,
                    percentage,
                    done,
                    ..
                } => {
                    self.progress = (!done).then(|| {
                        let mut s = title;
                        if let Some(m) = message {
                            s = format!("{s} {m}");
                        }
                        if let Some(p) = percentage {
                            s = format!("{s} ({p}%)");
                        }
                        s
                    });
                }
                LspEvent::Status { quiescent, .. } => {
                    let became = quiescent && !self.quiescent;
                    self.quiescent = quiescent;
                    if became {
                        self.progress = None;
                        let t = *self
                            .ready_after
                            .get_or_insert(self.started.elapsed().as_secs_f32());
                        if log_on() {
                            eprintln!("lsp: {} ready after {t:.2} s", self.server);
                        }
                        self.pull_diagnostics();
                    }
                }
                LspEvent::DiagnosticsRefresh => self.pull_diagnostics(),
                LspEvent::Diagnostics {
                    uri,
                    version,
                    items,
                    ..
                } if uri == self.uri => {
                    if version.is_some_and(|v| v != self.doc_version) {
                        continue; // for older text
                    }
                    if let Some(t) = self.pull_sent.take() {
                        self.diagnostics_ms = Some(t.elapsed().as_secs_f32() * 1000.0);
                    }
                    self.pull = None;
                    let editor = tree.get_mut_quiet::<EditorView>(editor_id).unwrap();
                    let errors = items
                        .iter()
                        .filter(|d| d.severity == Severity::Error)
                        .count();
                    self.problems = (errors, items.len() - errors);
                    let converted = items
                        .iter()
                        .filter(|d| matches!(d.severity, Severity::Error | Severity::Warning))
                        .map(|d| {
                            let b = &editor.buffer;
                            let start =
                                b.char_at_utf16(d.range.start.line, d.range.start.character);
                            let (line, col) = b.char_to_line_col(start);
                            // Underline to the end of the range, or of its
                            // first line; at least one character.
                            let end = if d.range.end.line == d.range.start.line {
                                b.char_at_utf16(d.range.end.line, d.range.end.character)
                            } else {
                                b.line_col_to_char(line, b.line_len(line))
                            };
                            let end_col = b.char_to_line_col(end).1.max(col + 1);
                            EditorDiagnostic {
                                runtime: false,
                                look: Default::default(),
                                line,
                                start: b.line_col_to_byte(line, col),
                                end: b.line_col_to_byte(
                                    line,
                                    end_col.min(b.line_len(line).max(col + 1)),
                                ),
                                message: d.message.clone(),
                                error: true,
                            }
                        })
                        .collect();
                    if log_on() {
                        eprintln!(
                            "lsp: diagnostics v{} in {:.1} ms: {} errors, {} other{}",
                            self.doc_version,
                            self.diagnostics_ms.unwrap_or(0.0),
                            self.problems.0,
                            self.problems.1,
                            items.first().map_or(String::new(), |d| format!(
                                " (first: line {} {:?})",
                                d.range.start.line + 1,
                                d.message.lines().next().unwrap_or("")
                            ))
                        );
                    }
                    for r in editor.set_diagnostics(converted) {
                        tree.invalidate(r);
                    }
                }
                LspEvent::Completion { id, items, ms } => {
                    let Some((want, start, caret, version)) = self.completion else {
                        continue;
                    };
                    if id != want {
                        continue;
                    }
                    self.completion = None;
                    self.completion_ms = Some(ms);
                    let editor = tree.get_mut_quiet::<EditorView>(editor_id).unwrap();
                    if editor.buffer.version() != version || editor.buffer.caret() != caret {
                        continue; // the user moved on; a newer request follows
                    }
                    let prefix: String = editor.buffer.rope().slice(start..caret).to_string();
                    let lower = prefix.to_lowercase();
                    let mut items: Vec<_> = items
                        .into_iter()
                        .filter(|i| i.filter_text.to_lowercase().starts_with(&lower))
                        .collect();
                    items.sort_by(|a, b| a.sort_text.cmp(&b.sort_text).then(a.label.cmp(&b.label)));
                    items.truncate(200);
                    if log_on() {
                        let top: Vec<&str> =
                            items.iter().take(6).map(|i| i.label.as_str()).collect();
                        eprintln!(
                            "lsp: completion for {prefix:?} in {ms:.1} ms: {} items ({}…)",
                            items.len(),
                            top.join(", ")
                        );
                    }
                    let items = items
                        .into_iter()
                        .map(|i| (i.label, i.detail.unwrap_or_default(), i.insert))
                        .collect();
                    completion.present(tree, editor_id, start, prefix.chars().count(), items);
                }
                LspEvent::RequestFailed { id, .. } => {
                    if self.pull == Some(id) {
                        self.pull = None;
                    }
                }
                LspEvent::Exited => self.progress = Some("rust-analyzer exited".into()),
                _ => {}
            }
        }
    }

    /// Status bar text.
    pub fn status(&self) -> String {
        let state = match &self.progress {
            Some(p) => format!("{}: {p}", self.server),
            None if self.quiescent => format!(
                "{} ready{}",
                self.server,
                self.ready_after
                    .map_or(String::new(), |s| format!(" in {s:.1} s"))
            ),
            None => format!("{}: working…", self.server),
        };
        let (e, w) = self.problems;
        let mut s = format!(
            "{state}  ·  {e} error{}, {w} other",
            if e == 1 { "" } else { "s" }
        );
        if let Some(ms) = self.diagnostics_ms {
            s.push_str(&format!("  ·  diagnostics {ms:.1} ms"));
        }
        if let Some(ms) = self.completion_ms {
            s.push_str(&format!("  ·  completion {ms:.1} ms"));
        }
        s
    }
}
