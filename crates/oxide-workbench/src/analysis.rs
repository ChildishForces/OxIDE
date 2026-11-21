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
//! - **Completion** for the active editor after identifier characters, `.`
//!   or `::`; a newer request cancels the older one, and an answer is used
//!   only if caret and version still match.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use oxide_editor::{EditorDiagnostic, EditorView};
use oxide_lsp::{LspClient, LspEvent, RequestId, Severity, path_to_uri};
use oxide_ui::Waker;
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::completion::Completion;
use crate::profile::LanguageServer;

struct Server {
    root: PathBuf,
    spec: usize,
    client: Option<LspClient>,
    name: String,
    progress: Option<String>,
    quiescent: bool,
    started: Instant,
    ready_after: Option<f32>,
}

struct Doc {
    server: usize,
    uri: String,
    sent_version: u64,
    doc_version: i64,
    pull: Option<RequestId>,
}

/// A pending completion: server, request, editor, prefix start, caret and
/// buffer version it was asked for.
type PendingCompletion = (usize, RequestId, WidgetId, usize, usize, u64);

pub struct Analysis {
    specs: Vec<LanguageServer>,
    servers: Vec<Server>,
    docs: HashMap<WidgetId, Doc>,
    pending: Option<PendingCompletion>,
    pub completion: Completion,
    /// Last diagnostics/completion latency, for the status bar.
    pub completion_ms: Option<f32>,
}

impl Analysis {
    pub fn new(specs: Vec<LanguageServer>) -> Self {
        Self {
            specs,
            servers: Vec::new(),
            docs: HashMap::new(),
            pending: None,
            completion: Completion::default(),
            completion_ms: None,
        }
    }

    fn server_for(&mut self, path: &Path, waker: &Waker) -> Option<usize> {
        let ext = path.extension()?.to_str()?;
        let spec = self
            .specs
            .iter()
            .position(|s| s.extensions.contains(&ext))?;
        let root = (self.specs[spec].root_for)(path)?;
        if let Some(i) = self
            .servers
            .iter()
            .position(|s| s.spec == spec && s.root == root)
        {
            return Some(i);
        }
        let s = &self.specs[spec];
        let w = waker.clone();
        let client = LspClient::spawn(&s.command, &root, s.settings.clone(), move || w.wake()).ok();
        let progress = if client.is_some() {
            Some("starting".into())
        } else {
            Some(format!("{} not found", s.command))
        };
        self.servers.push(Server {
            root,
            spec,
            client,
            name: s.command.clone(),
            progress,
            quiescent: false,
            started: Instant::now(),
            ready_after: None,
        });
        Some(self.servers.len() - 1)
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
        // Closed documents.
        let gone: Vec<WidgetId> = self
            .docs
            .keys()
            .filter(|id| !open_docs.iter().any(|(d, _)| d == *id))
            .copied()
            .collect();
        for id in gone {
            let doc = self.docs.remove(&id).unwrap();
            if let Some(c) = &self.servers[doc.server].client {
                c.did_close(&doc.uri);
            }
        }
        // New documents.
        for (id, path) in open_docs {
            if self.docs.contains_key(id) {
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
            if let Some(c) = &self.servers[server].client {
                c.did_open(&uri, self.specs[spec].language_id, 0, &editor.buffer.text());
            }
            self.docs.insert(
                *id,
                Doc {
                    server,
                    uri,
                    sent_version: editor.buffer.version,
                    doc_version: 0,
                    pull: None,
                },
            );
        }
        // Edits.
        for (id, doc) in &mut self.docs {
            let Some(editor) = tree.get_mut_quiet::<EditorView>(*id) else {
                continue;
            };
            // A document opened this frame was sent its current text, so
            // this frame's changes are already in it.
            if editor.buffer.version == doc.sent_version {
                continue;
            }
            let Some(changes) = changes.get(id) else {
                continue;
            };
            doc.sent_version = editor.buffer.version;
            doc.doc_version += 1;
            if let Some(c) = &self.servers[doc.server].client {
                c.did_change(&doc.uri, doc.doc_version, changes);
                if let Some(p) = doc.pull.take() {
                    c.cancel(p);
                }
                doc.pull = Some(c.pull_diagnostics(&doc.uri, doc.doc_version));
            }
        }
        // Completion for the active editor.
        let Some(active) = active else { return };
        let Some(typed) = self.completion.changed(tree, active) else {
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
        let Some(doc) = self.docs.get(&active) else {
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
            None => {
                self.completion.close(tree);
                return;
            }
        };
        let id = client.completion(&doc.uri, editor.buffer.utf16_position(caret), trigger);
        self.pending = Some((doc.server, id, active, start, caret, editor.buffer.version));
    }

    /// Drain every server's events (on wake and each frame).
    pub fn poll(&mut self, tree: &mut WidgetTree) {
        for s in 0..self.servers.len() {
            let events = match &self.servers[s].client {
                Some(c) => c.events(),
                None => continue,
            };
            for event in events {
                self.handle(tree, s, event);
            }
        }
    }

    fn pull_all(&mut self, server: usize) {
        let Some(c) = &self.servers[server].client else {
            return;
        };
        for doc in self.docs.values_mut().filter(|d| d.server == server) {
            if let Some(p) = doc.pull.take() {
                c.cancel(p);
            }
            doc.pull = Some(c.pull_diagnostics(&doc.uri, doc.doc_version));
        }
    }

    fn handle(&mut self, tree: &mut WidgetTree, s: usize, event: LspEvent) {
        match event {
            LspEvent::Initialized { server } => self.servers[s].name = server,
            LspEvent::Progress {
                title,
                message,
                percentage,
                done,
            } => {
                self.servers[s].progress = (!done).then(|| {
                    let mut t = title;
                    if let Some(m) = message {
                        t = format!("{t} {m}");
                    }
                    if let Some(p) = percentage {
                        t = format!("{t} ({p}%)");
                    }
                    t
                });
            }
            LspEvent::Status { quiescent, .. } => {
                let server = &mut self.servers[s];
                let became = quiescent && !server.quiescent;
                server.quiescent = quiescent;
                if became {
                    server.progress = None;
                    server
                        .ready_after
                        .get_or_insert(server.started.elapsed().as_secs_f32());
                    self.pull_all(s);
                }
            }
            LspEvent::DiagnosticsRefresh => self.pull_all(s),
            LspEvent::Diagnostics {
                uri,
                version,
                items,
            } => {
                let Some((&id, doc)) = self
                    .docs
                    .iter_mut()
                    .find(|(_, d)| d.server == s && d.uri == uri)
                else {
                    return;
                };
                if version.is_some_and(|v| v != doc.doc_version) {
                    return; // for older text
                }
                doc.pull = None;
                let Some(editor) = tree.get_mut_quiet::<EditorView>(id) else {
                    return;
                };
                let converted = items
                    .iter()
                    .filter(|d| matches!(d.severity, Severity::Error | Severity::Warning))
                    .map(|d| {
                        let b = &editor.buffer;
                        let start = b.char_at_utf16(d.range.start.line, d.range.start.character);
                        let (line, col) = b.char_to_line_col(start);
                        // To the end of the range, or of its first line; at
                        // least one character.
                        let end = if d.range.end.line == d.range.start.line {
                            b.char_at_utf16(d.range.end.line, d.range.end.character)
                        } else {
                            b.line_col_to_char(line, b.line_len(line))
                        };
                        let end_col = b
                            .char_to_line_col(end)
                            .1
                            .max(col + 1)
                            .min(b.line_len(line).max(col + 1));
                        EditorDiagnostic {
                            line,
                            start: b.line_col_to_byte(line, col),
                            end: b.line_col_to_byte(line, end_col),
                            message: d.message.clone(),
                        }
                    })
                    .collect();
                for r in editor.set_diagnostics(converted) {
                    tree.invalidate(r);
                }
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
                if editor.buffer.version != version || editor.buffer.caret() != caret {
                    return; // the user moved on; a newer request follows
                }
                let prefix: String = editor.buffer.rope().slice(start..caret).to_string();
                let lower = prefix.to_lowercase();
                let mut items: Vec<_> = items
                    .into_iter()
                    .filter(|i| i.filter_text.to_lowercase().starts_with(&lower))
                    .collect();
                items.sort_by(|a, b| a.sort_text.cmp(&b.sort_text).then(a.label.cmp(&b.label)));
                items.truncate(200);
                let items = items
                    .into_iter()
                    .map(|i| (i.label, i.detail.unwrap_or_default(), i.insert))
                    .collect();
                self.completion
                    .present(tree, editor_id, start, prefix.chars().count(), items);
            }
            LspEvent::RequestFailed { id, .. } => {
                for doc in self.docs.values_mut() {
                    if doc.pull == Some(id) {
                        doc.pull = None;
                    }
                }
            }
            LspEvent::Exited => self.servers[s].progress = Some("exited".into()),
        }
    }

    /// Status-bar text, one segment per server.
    pub fn status(&self) -> Vec<String> {
        self.servers
            .iter()
            .map(|s| match &s.progress {
                Some(p) => format!("{}: {p}", s.name),
                None if s.quiescent => format!(
                    "{} ready{}",
                    s.name,
                    s.ready_after
                        .map_or(String::new(), |t| format!(" in {t:.1} s"))
                ),
                None => format!("{}: working…", s.name),
            })
            .collect()
    }

    /// How many problems a document shows (its squiggles).
    pub fn problems(tree: &mut WidgetTree, editor: WidgetId) -> usize {
        tree.get_mut_quiet::<EditorView>(editor)
            .map_or(0, |e| e.diagnostics().len())
    }
}
