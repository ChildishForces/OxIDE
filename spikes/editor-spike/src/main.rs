//! Phase 0 editor demo: type in a real editor while a salsa analysis runs
//! on background threads and squiggles update live (DECISIONS.md D-033's
//! three tiers: UI thread → analysis thread → worker pool).
//!
//! ```text
//! editor-spike [FILE] [--snapshot out.png]
//! ```
//! With no FILE, opens a demo module inside a generated 400-file workspace
//! (so calls like `f12_3(...)` resolve across files).

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use accesskit::{NodeId, Role, TreeId, TreeInfo, TreeUpdate};
use core_spike::corpus;
use core_spike::db::{Db, RootDatabase, SourceFile, diagnostics};
use oxide_editor::{EditorDiagnostic, EditorView, highlight};
use oxide_render::{Quad, Rect, TextStyle};
use oxide_ui::{Cx, HostOptions, PaintCx, View, Waker, theme};
use rayon::prelude::*;
use salsa::{Cancelled, Setter};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::WindowEvent;

const STATUS: f32 = 26.0;
const WORKSPACE_FILES: usize = 400;

const DEMO_HEADER: &str = "\
// OxIDE editor demo (Phase 0).
//
// This file lives in a generated 400-file workspace. Every `name(...)` call
// must resolve to a function defined somewhere in it; calls that don't get a
// red squiggle. Analysis runs on background threads and never blocks typing.
//
// Things to try:
//  - Fix `missing_*` calls below, or call a real function like f12_3(input, 0).
//  - Type `fn hello() {` on an empty line, then call `hello()` anywhere.
//  - Hover a squiggle; watch the status bar's analysis latency.
//  - Cmd+Z / Cmd+Shift+Z, Cmd+D duplicate line, Cmd+Backspace delete line,
//    Alt+arrows by word, Cmd+arrows to line/document edges, double/triple click.
//  - IME: switch to a Japanese/Pinyin input method and type.

";

// ── Analysis tier ─────────────────────────────────────────────────────────

struct Edit {
    version: u64,
    text: String,
    sent: Instant,
}

enum Result {
    File {
        version: u64,
        diagnostics: Vec<EditorDiagnostic>,
        sent: Instant,
        compute_ms: f32,
    },
    Workspace {
        version: u64,
        unresolved: usize,
        ms: f32,
    },
}

/// Owns the salsa database (the only `&mut`), applies coalesced edits and
/// fans work out to rayon on snapshots. Never runs on the UI thread.
fn analysis_thread(
    mut db: RootDatabase,
    file: SourceFile,
    edits: Receiver<Edit>,
    results: Sender<Result>,
    waker: Waker,
) {
    while let Ok(first) = edits.recv() {
        // Coalesce a burst of keystrokes into the newest text.
        let edit = edits.try_iter().last().unwrap_or(first);
        // Cancels any in-flight worker and waits for it to drop its snapshot.
        file.set_text(&mut db).to(edit.text);

        let snapshot = db.clone();
        let results = results.clone();
        let waker = waker.clone();
        let (version, sent) = (edit.version, edit.sent);
        rayon::spawn(move || {
            // 1. The open file first: what the user is looking at.
            let t = Instant::now();
            let Ok(diags) = Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                diagnostics(&snapshot, file).clone()
            })) else {
                return;
            };
            let compute_ms = t.elapsed().as_secs_f32() * 1000.0;
            let editor_diags = diags
                .into_iter()
                .map(|d| EditorDiagnostic {
                    line: d.line as usize,
                    start: d.start as usize,
                    end: d.end as usize,
                    message: d.message,
                })
                .collect();
            let _ = results.send(Result::File {
                version,
                diagnostics: editor_diags,
                sent,
                compute_ms,
            });
            waker.wake();

            // 2. Then the whole workspace, in parallel; an edit cancels it.
            let t = Instant::now();
            let files = snapshot.workspace().files(&snapshot).clone();
            let base = std::sync::Mutex::new(snapshot.clone());
            let total: std::result::Result<usize, Cancelled> = files
                .par_iter()
                .map_init(
                    || base.lock().unwrap().clone(),
                    |db, &f| {
                        Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                            use salsa::Database;
                            db.unwind_if_revision_cancelled();
                            diagnostics(db, f).len()
                        }))
                    },
                )
                .try_reduce(|| 0, |a, b| Ok(a + b));
            drop(base);
            drop(snapshot);
            if let Ok(unresolved) = total {
                let ms = t.elapsed().as_secs_f32() * 1000.0;
                let _ = results.send(Result::Workspace {
                    version,
                    unresolved,
                    ms,
                });
                waker.wake();
            }
        });
    }
}

// ── UI tier ───────────────────────────────────────────────────────────────

struct Demo {
    editor: EditorView,
    edits: Sender<Edit>,
    results: Receiver<Result>,
    /// Lazily started on the first update, once a Waker exists.
    pending_start: Option<(RootDatabase, SourceFile, Receiver<Edit>, Sender<Result>)>,
    sent_version: u64,
    diag_version: u64,
    analysis_ms: f32,
    compute_ms: f32,
    workspace: Option<(u64, usize, f32)>,
    ime_rect: Rect,
    style: TextStyle,
    /// Snapshot mode: block until the first analysis lands, then scroll to
    /// the first problem, so the PNG shows the full pipeline working.
    snapshot: bool,
}

impl Demo {
    fn send_if_changed(&mut self) {
        let v = self.editor.buffer.version;
        if v != self.sent_version {
            self.sent_version = v;
            let _ = self.edits.send(Edit {
                version: v,
                text: self.editor.buffer.text(),
                sent: Instant::now(),
            });
        }
    }
}

impl Demo {
    fn apply(&mut self, result: Result) {
        match result {
            Result::File {
                version,
                diagnostics,
                sent,
                compute_ms,
            } => {
                // Results for text that has since changed are still shown
                // (lines rarely shift during typing) until the fresh ones
                // land a millisecond later.
                if version >= self.diag_version {
                    self.diag_version = version;
                    self.editor.set_diagnostics(diagnostics);
                    self.analysis_ms = sent.elapsed().as_secs_f32() * 1000.0;
                    self.compute_ms = compute_ms;
                }
            }
            Result::Workspace {
                version,
                unresolved,
                ms,
            } => {
                self.workspace = Some((version, unresolved, ms));
            }
        }
    }
}

impl View for Demo {
    fn update(&mut self, cx: &mut Cx, dt: f32) -> bool {
        if let Some((db, file, rx, tx)) = self.pending_start.take() {
            let waker = cx.waker();
            thread::Builder::new()
                .name("analysis".into())
                .spawn(move || analysis_thread(db, file, rx, tx, waker))
                .expect("spawn analysis thread");
            cx.window.set_ime_allowed(true);
            // Analyse the initial text.
            self.sent_version = u64::MAX;
            self.send_if_changed();
            if self.snapshot {
                let deadline = Instant::now() + std::time::Duration::from_secs(10);
                while self.workspace.is_none() && Instant::now() < deadline {
                    if let Ok(r) = self
                        .results
                        .recv_timeout(std::time::Duration::from_millis(50))
                    {
                        self.apply(r);
                    }
                }
                if let Some(line) = self.editor.diagnostics().first().map(|d| d.line) {
                    let at = self.editor.buffer.line_col_to_char(line, 0);
                    self.editor.buffer.set_caret(at, false);
                    self.editor.scroll_y = (line as f32 - 6.0).max(0.0) * oxide_editor::LINE_HEIGHT;
                }
            }
        }
        if self.editor.caret_rect != self.ime_rect {
            self.ime_rect = self.editor.caret_rect;
            let r = self.ime_rect;
            cx.window.set_ime_cursor_area(
                LogicalPosition::new(r.x as f64, r.y as f64),
                LogicalSize::new(r.w as f64, r.h as f64),
            );
        }
        self.editor.update(dt)
    }

    fn paint(&mut self, cx: &mut PaintCx, ui: &Cx) {
        let (w, h) = cx.size;
        let body = h - STATUS;
        self.editor
            .paint(cx, Rect::new(0.0, 0.0, w, body), ui.cursor);

        // Status bar.
        let s = cx.scale;
        cx.scene
            .quad(Quad::fill(Rect::new(0.0, body, w, STATUS), theme::PANEL));
        cx.scene
            .quad(Quad::fill(Rect::new(0.0, body, w, 1.0), theme::BORDER));
        let (line, col) = self
            .editor
            .buffer
            .char_to_line_col(self.editor.buffer.caret());
        let problems = self.editor.diagnostics().len();
        let fresh = self.diag_version == self.editor.buffer.version;
        let ws = match self.workspace {
            Some((v, n, ms)) if v == self.editor.buffer.version => {
                format!("workspace: {n} unresolved in {WORKSPACE_FILES} files ({ms:.1} ms)")
            }
            Some((_, n, _)) => format!("workspace: {n} unresolved (updating…)"),
            None => "workspace: analysing…".into(),
        };
        let (iv, cpu) = ui.timer.recent(120);
        let left = format!(
            "{}:{}  {}  ·  {} problem{} {}  ·  file analysis {:.2} ms ({:.2} ms after keystroke)  ·  {ws}",
            line + 1,
            col + 1,
            if self.editor.is_dirty() {
                "modified"
            } else {
                "saved"
            },
            problems,
            if problems == 1 { "" } else { "s" },
            if fresh { "" } else { "(updating…)" },
            self.compute_ms,
            self.analysis_ms,
        );
        let right = format!(
            "{:.0} Hz  frame p50 {:.2} p99 {:.2} ms  cpu p99 {:.2} ms",
            1000.0 / ui.refresh_ms,
            iv.p50,
            iv.p99,
            cpu.p99
        );
        let left = self.editor.status.clone().unwrap_or(left);
        for (text, right_align) in [(left, false), (right, true)] {
            let line = cx
                .text
                .shape_line(&text, &[], theme::TEXT_MUTED, &self.style, s);
            let x = if right_align {
                w - 12.0 - line.width / s
            } else {
                12.0
            };
            cx.text.paint_line(
                cx.scene,
                &line,
                (x, body + (STATUS - line.height / s) / 2.0),
            );
        }
    }

    fn event(&mut self, cx: &mut Cx, event: &WindowEvent) {
        if matches!(event, WindowEvent::KeyboardInput { .. }) {
            self.editor.status = None;
        }
        if self.editor.event(cx, event) {
            cx.request_redraw();
        }
        self.send_if_changed();
    }

    fn wake(&mut self, cx: &mut Cx) {
        while let Ok(result) = self.results.try_recv() {
            self.apply(result);
        }
        cx.request_redraw();
    }

    fn accessibility(&mut self, cx: &Cx) -> TreeUpdate {
        let mut window = accesskit::Node::new(Role::Window);
        window.set_label("OxIDE editor demo");
        window.set_children(vec![NodeId(1)]);
        let mut editor = accesskit::Node::new(Role::MultilineTextInput);
        editor.set_label("Editor");
        let (w, h) = cx.size;
        editor.set_bounds(accesskit::Rect {
            x0: 0.0,
            y0: 0.0,
            x1: (w * cx.scale) as f64,
            y1: ((h - STATUS) * cx.scale) as f64,
        });
        TreeUpdate {
            nodes: vec![(NodeId(0), window), (NodeId(1), editor)],
            tree: Some(TreeInfo::new(NodeId(0))),
            tree_id: TreeId::ROOT,
            focus: NodeId(1),
        }
    }

    fn accessibility_action(&mut self, _cx: &mut Cx, _request: accesskit::ActionRequest) {}
}

fn main() {
    let mut path = None;
    let mut snapshot = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--snapshot" => snapshot = args.next().map(PathBuf::from),
            _ => path = Some(PathBuf::from(a)),
        }
    }

    let mut files = corpus::generate(WORKSPACE_FILES);
    let text = match &path {
        Some(p) => std::fs::read_to_string(p).unwrap_or_else(|e| {
            eprintln!("can't read {}: {e}", p.display());
            std::process::exit(1)
        }),
        None => format!("{DEMO_HEADER}{}", files[0].1),
    };
    files[0].1 = text.clone();
    let db = RootDatabase::new(files);
    let file = db.workspace().files(&db)[0];

    let (edit_tx, edit_rx) = mpsc::channel();
    let (result_tx, result_rx) = mpsc::channel();
    let mut editor = EditorView::new(&text, path.clone(), Box::new(highlight::rust_like));
    // Start with the caret on the first function, below the header.
    if path.is_none() {
        let line = DEMO_HEADER.lines().count() + 3;
        let at = editor.buffer.line_col_to_char(line, 4);
        editor.buffer.set_caret(at, false);
    }
    let demo = Demo {
        editor,
        edits: edit_tx,
        results: result_rx,
        pending_start: Some((db, file, edit_rx, result_tx)),
        sent_version: 0,
        diag_version: 0,
        analysis_ms: 0.0,
        compute_ms: 0.0,
        workspace: None,
        ime_rect: Rect::default(),
        snapshot: snapshot.is_some(),
        style: TextStyle {
            family: theme::UI_FONT.into(),
            size: 12.0,
            line_height: 1.3,
        },
    };
    let title = match &path {
        Some(p) => format!("OxIDE — {}", p.display()),
        None => "OxIDE — editor demo".into(),
    };
    oxide_ui::run(
        demo,
        HostOptions {
            title,
            size: (1280.0, 860.0),
            background: theme::BG,
            snapshot,
        },
    );
}
