//! Phase 0 editor demo: type in a real editor while a salsa analysis runs
//! on background threads and squiggles update live (D-033's
//! three tiers: UI thread → analysis thread → worker pool).
//!
//! ```text
//! editor-spike [FILE] [--snapshot out.png] [--verify-partial] [--bench-slide SECS]
//! ```
//! ⌘1 slides the Project tool window in and out. `--bench-slide` opens a
//! 100k-line file and scrolls it every frame while the tool window slides
//! in and out every 0.75 s, then prints frame timings (PLAN §2.7).
//! With no FILE, opens a demo module inside a generated 400-file workspace
//! (so calls like `f12_3(...)` resolve across files).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use core_spike::corpus;
use core_spike::db::{Db, RootDatabase, SourceFile, diagnostics};
use oxide_editor::{EditorDiagnostic, EditorView};
use oxide_render::Rect;
use oxide_ui::kit::taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{
    Label, Panel, Popup, PopupItem, PopupList, is_leading_visible, set_leading_visible, split_view,
};
use oxide_ui::kit::{
    Action, KitWindow, OverlayOptions, WidgetId, WidgetTree, WindowDelegate, actions,
};
use oxide_ui::tree::{FileTree, TreeView};
use oxide_ui::{Cx, HostOptions, Waker, theme};
use rayon::prelude::*;
use salsa::{Cancelled, Setter};

mod lsp;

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
//  - Completion: type `f12` — ↑↓ to choose, Enter/Tab to accept, Esc closes.
//  - Find Action: ⇧⌘A, type a command (`dup`, `undo`), Enter runs it.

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
                    runtime: false,
                    look: Default::default(),
                    line: d.line as usize,
                    start: d.start as usize,
                    end: d.end as usize,
                    message: d.message,
                    error: true,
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

/// Window delegate: bridges the editor widget and the analysis thread, and
/// keeps the status bar current.
/// `--bench-slide`: scroll the editor every frame while the Project tool
/// window slides in and out (PLAN §2.7's Phase 0 animation test).
struct SlideBench {
    start: Instant,
    secs: f32,
    last_toggle: Instant,
    toggles: u32,
    /// Px per second.
    speed: f32,
    direction: f32,
    /// Frames already recorded when the bench started.
    skip: usize,
    /// Frames recorded when the warm-up ended (`usize::MAX` until then).
    measured_from: usize,
}

/// The window is still activating for about a second after launch (the
/// first frames wait for the compositor); measure after this.
const WARMUP: f32 = 1.5;

struct Demo {
    /// rust-analyzer over LSP when the file is in a Cargo workspace (D-068);
    /// otherwise the demo's own salsa analysis.
    lsp: Option<lsp::LspMode>,
    editor: WidgetId,
    split: WidgetId,
    project: WidgetId,
    bench: Option<SlideBench>,
    status_left: WidgetId,
    status_right: WidgetId,
    edits: Sender<Edit>,
    results: Receiver<Result>,
    /// Lazily started on the first frame, once a Waker exists.
    pending_start: Option<(RootDatabase, SourceFile, Receiver<Edit>, Sender<Result>)>,
    sent_version: u64,
    diag_version: u64,
    analysis_ms: f32,
    compute_ms: f32,
    workspace: Option<(u64, usize, f32)>,
    /// Snapshot mode: block until analysis lands, then scroll to the first
    /// problem, so the PNG shows the whole pipeline working.
    snapshot: bool,
    completion: Completion,
}

/// IntelliJ-style completion lookup driven from the delegate: typing an
/// identifier shows workspace function names starting with it; arrows and
/// Enter go to the popup (it takes keys first), other keys keep typing.
struct Completion {
    /// (name, detail) for every function in the workspace.
    names: Rc<Vec<(String, String)>>,
    /// The open popup and its list.
    open: Option<(WidgetId, WidgetId)>,
    /// Labels currently shown, and where the typed prefix starts.
    shown: Rc<RefCell<Vec<String>>>,
    prefix_start: Rc<Cell<usize>>,
    /// Set by accept so the edit it makes doesn't reopen the popup.
    just_accepted: Rc<Cell<bool>>,
    last: (u64, usize),
}

impl Completion {
    fn new(names: Vec<(String, String)>) -> Self {
        Self {
            names: Rc::new(names),
            open: None,
            shown: Rc::default(),
            prefix_start: Rc::default(),
            just_accepted: Rc::default(),
            last: (0, usize::MAX),
        }
    }

    fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, _)) = self.open.take() {
            tree.close_overlay(popup);
        }
    }

    /// Called every frame: open, refilter, move or close the popup to match
    /// what the user just did in the editor.
    /// What the user just did, if completion should react: `None` = the
    /// caret didn't move. Closes the popup when the caret moved without
    /// typing, or right after an accept.
    fn changed(&mut self, tree: &mut WidgetTree, editor_id: WidgetId) -> Option<bool> {
        if let Some((popup, _)) = self.open
            && !tree.is_overlay(popup)
        {
            self.open = None; // closed itself (Escape, accept, outside click)
        }
        let editor = tree.get_mut_quiet::<EditorView>(editor_id).unwrap();
        let state = (editor.buffer.version(), editor.buffer.caret());
        if state == self.last {
            return None;
        }
        let typed = state.0 != self.last.0;
        self.last = state;
        if !typed || self.just_accepted.replace(false) {
            self.close(tree);
            return Some(false);
        }
        Some(true)
    }

    /// Local source (the demo): workspace function names starting with the
    /// word before the caret. Called every frame.
    fn sync(&mut self, tree: &mut WidgetTree, editor_id: WidgetId) {
        if self.changed(tree, editor_id) != Some(true) {
            return;
        }
        let editor = tree.get_mut_quiet::<EditorView>(editor_id).unwrap();
        let Some((start, prefix)) = editor.word_before_caret() else {
            self.close(tree);
            return;
        };
        let lower = prefix.to_lowercase();
        let mut matches: Vec<&(String, String)> = self
            .names
            .iter()
            .filter(|(n, _)| n.len() > prefix.len() && n.to_lowercase().starts_with(&lower))
            .collect();
        matches.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then(a.0.cmp(&b.0)));
        matches.truncate(200);
        let items = matches
            .iter()
            .map(|(n, d)| (n.clone(), d.clone(), n.clone()))
            .collect();
        self.present(tree, editor_id, start, prefix.len(), items);
    }

    /// Show (or update, or close if empty) the popup: `items` are
    /// (label, detail, text to insert), anchored at `start`, the first char
    /// of the typed prefix (`prefix_len` chars are highlighted).
    fn present(
        &mut self,
        tree: &mut WidgetTree,
        editor_id: WidgetId,
        start: usize,
        prefix_len: usize,
        items: Vec<(String, String, String)>,
    ) {
        if items.is_empty() {
            self.close(tree);
            return;
        }
        *self.shown.borrow_mut() = items.iter().map(|i| i.2.clone()).collect();
        let items: Vec<PopupItem> = items
            .into_iter()
            .map(|(label, detail, _)| PopupItem {
                label,
                detail,
                ..Default::default()
            })
            .collect();
        self.prefix_start.set(start);
        // Anchor at the start of the word: the popup stays put while typing.
        let editor = tree.get_mut_quiet::<EditorView>(editor_id).unwrap();
        let cell = editor.char_rect(start);
        let anchor = Rect::new(cell.x - 8.0, cell.y, cell.w, cell.h);
        match self.open {
            Some((popup, list)) => {
                if let Some(l) = tree.get_mut::<PopupList>(list) {
                    l.set_items(items, prefix_len);
                }
                tree.move_overlay(popup, anchor);
            }
            None => {
                let popup = tree.show_overlay(
                    Popup::default(),
                    anchor,
                    OverlayOptions {
                        takes_keys_first: true,
                        ..Default::default()
                    },
                );
                let (shown, start, accepted) = (
                    self.shown.clone(),
                    self.prefix_start.clone(),
                    self.just_accepted.clone(),
                );
                let mut list = PopupList::new(items, prefix_len).on_accept(move |cx, i| {
                    let Some(insert) = shown.borrow().get(i).cloned() else {
                        return;
                    };
                    if let Some(e) = cx.widget_mut_quiet::<EditorView>(editor_id) {
                        let caret = e.buffer.caret();
                        for r in e.replace_chars(start.get()..caret, &insert) {
                            cx.invalidate(r);
                        }
                        accepted.set(true);
                    }
                });
                list.overlay = Some(popup);
                let list = tree.add_child(popup, list);
                self.open = Some((popup, list));
            }
        }
    }
}

/// Set a label's text, marking it dirty only if the text changed.
fn set_label(tree: &mut WidgetTree, id: WidgetId, text: String) {
    if tree
        .get_mut_quiet::<Label>(id)
        .is_some_and(|l| l.text() != text)
        && let Some(l) = tree.get_mut::<Label>(id)
    {
        l.set_text(text);
    }
}

impl Demo {
    fn editor<'a>(&self, tree: &'a mut WidgetTree) -> &'a mut EditorView {
        tree.get_mut_quiet::<EditorView>(self.editor)
            .expect("editor widget")
    }

    fn send_if_changed(&mut self, tree: &mut WidgetTree) {
        let editor = self.editor(tree);
        let v = editor.buffer.version();
        if v != self.sent_version {
            let text = editor.buffer.text();
            self.sent_version = v;
            let _ = self.edits.send(Edit {
                version: v,
                text,
                sent: Instant::now(),
            });
        }
    }

    fn apply(&mut self, tree: &mut WidgetTree, result: Result) {
        match result {
            Result::File {
                version,
                diagnostics,
                sent,
                compute_ms,
            } => {
                // Results for text that has since changed are still shown
                // (lines rarely shift during typing) until fresh ones land.
                if version >= self.diag_version {
                    self.diag_version = version;
                    let dirty = self.editor(tree).set_diagnostics(diagnostics);
                    for r in dirty {
                        tree.invalidate(r);
                    }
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

    fn update_status(&mut self, tree: &mut WidgetTree, cx: &Cx) {
        let editor = self.editor(tree);
        let (line, col) = editor.buffer.char_to_line_col(editor.buffer.caret());
        let version = editor.buffer.version();
        let problems = editor.diagnostics().len();
        let dirty = editor.is_dirty();
        let status = editor.status.clone();
        let fresh = self.diag_version == version;
        let ws = match self.workspace {
            Some((v, n, ms)) if v == version => {
                format!("workspace: {n} unresolved in {WORKSPACE_FILES} files ({ms:.1} ms)")
            }
            Some((_, n, _)) => format!("workspace: {n} unresolved (updating…)"),
            None => "workspace: analysing…".into(),
        };
        if let Some(lsp) = &self.lsp {
            let left = status.unwrap_or_else(|| {
                format!(
                    "{}:{}  {}  ·  {}",
                    line + 1,
                    col + 1,
                    if dirty { "modified" } else { "saved" },
                    lsp.status()
                )
            });
            let _ = (problems, fresh, ws);
            set_label(tree, self.status_left, left);
            let right = format!("{:.0} Hz  ·  ⌘⌥⇧F flashes repaints", 1000.0 / cx.refresh_ms);
            set_label(tree, self.status_right, right);
            return;
        }
        let left = status.unwrap_or_else(|| {
            format!(
                "{}:{}  {}  ·  {} problem{} {}  ·  file analysis {:.2} ms ({:.2} ms after keystroke)  ·  {ws}",
                line + 1,
                col + 1,
                if dirty { "modified" } else { "saved" },
                problems,
                if problems == 1 { "" } else { "s" },
                if fresh { "" } else { "(updating…)" },
                self.compute_ms,
                self.analysis_ms,
            )
        });
        set_label(tree, self.status_left, left);
        let right = format!("{:.0} Hz  ·  ⌘⌥⇧F flashes repaints", 1000.0 / cx.refresh_ms);
        set_label(tree, self.status_right, right);
    }
}

impl WindowDelegate for Demo {
    fn perform_action(&mut self, tree: &mut WidgetTree, _cx: &mut Cx, action: &Action) -> bool {
        if *action == actions::PROJECT_TOOL_WINDOW {
            // IntelliJ's ⌘1: show and focus the tool window; if it's
            // already focused, hide it and return focus to the editor.
            let visible = is_leading_visible(tree, self.split);
            if visible && tree.focused() == Some(self.project) {
                set_leading_visible(tree, self.split, false, true);
                tree.set_focus(Some(self.editor));
            } else {
                if !visible {
                    set_leading_visible(tree, self.split, true, true);
                }
                tree.set_focus(Some(self.project));
            }
            return true;
        }
        false
    }

    fn validate_action(&self, action: &Action) -> bool {
        *action == actions::PROJECT_TOOL_WINDOW
    }

    fn update(&mut self, tree: &mut WidgetTree, cx: &mut Cx, dt: f32) -> bool {
        let Some(b) = self.bench.as_mut() else {
            return false;
        };
        if b.skip == usize::MAX {
            // A window launched from a shell isn't considered visible
            // until focused (CLAUDE.md, environment gotchas).
            cx.window.focus_window();
            b.skip = cx.timer.intervals.len();
            if std::env::var_os("OXIDE_TRACE_STALLS").is_some() {
                eprintln!("bench starts");
            }
            b.start = Instant::now();
            b.last_toggle = b.start;
        }
        // Scroll the editor through the real event path (blits); turn
        // round at either end.
        let f = tree.frame(self.editor);
        if f.w > 0.0 {
            let pos = (f.x + f.w / 2.0, f.y + f.h / 2.0);
            let scroll_y = |t: &mut WidgetTree| {
                t.get_mut_quiet::<EditorView>(self.editor)
                    .map(|e| e.scroll_y)
            };
            let before = scroll_y(tree);
            tree.scroll(pos, 0.0, b.speed * b.direction * dt.min(0.05), true);
            if scroll_y(tree) == before {
                b.direction = -b.direction;
            }
        }
        if dt > 0.025 && std::env::var_os("OXIDE_TRACE_STALLS").is_some() {
            eprintln!(
                "gap at {:.2} s into the bench: {:.1} ms since the last frame",
                b.start.elapsed().as_secs_f32(),
                dt * 1000.0
            );
        }
        if b.last_toggle.elapsed().as_secs_f32() >= 0.75 {
            b.last_toggle = Instant::now();
            b.toggles += 1;
            let visible = is_leading_visible(tree, self.split);
            set_leading_visible(tree, self.split, !visible, true);
        }
        if b.measured_from == usize::MAX && b.start.elapsed().as_secs_f32() >= WARMUP {
            b.measured_from = cx.timer.intervals.len();
        }
        if b.start.elapsed().as_secs_f32() >= b.secs + WARMUP {
            let warm = &cx.timer.intervals[b.skip.min(b.measured_from)..b.measured_from];
            println!(
                "warm-up ({WARMUP} s after launch, excluded): {} frames, {} dropped, longest {:.1} ms",
                warm.len(),
                oxide_ui::stats::dropped_frames(warm, cx.refresh_ms),
                warm.iter().copied().fold(0.0, f32::max)
            );
            let iv = &cx.timer.intervals[b.measured_from..];
            let cpu = &cx.timer.cpu[b.measured_from.min(cx.timer.cpu.len())..];
            let (i, c) = (
                oxide_ui::stats::Summary::of(iv),
                oxide_ui::stats::Summary::of(cpu),
            );
            println!(
                "== editor-spike slide bench ({:.0} s, {} toggles) ==",
                b.secs, b.toggles
            );
            println!(
                "frames {}  ·  interval p50 {:.2} p99 {:.2} max {:.2} ms  ·  refresh {:.2} ms",
                i.count, i.p50, i.p99, i.max, cx.refresh_ms
            );
            println!(
                "dropped (> 1.5× refresh): {}",
                oxide_ui::stats::dropped_frames(iv, cx.refresh_ms)
            );
            println!(
                "CPU per frame: mean {:.2} p50 {:.2} p95 {:.2} p99 {:.2} max {:.2} ms",
                c.mean, c.p50, c.p95, c.p99, c.max
            );
            cx.exit();
            return false;
        }
        true
    }

    fn will_draw(&mut self, tree: &mut WidgetTree, cx: &Cx) {
        if let Some(lsp) = self.lsp.as_mut() {
            if self.pending_start.take().is_some() {
                let waker = cx.waker();
                let editor = tree.get_mut_quiet::<EditorView>(self.editor).unwrap();
                lsp.start(editor, waker);
                tree.set_focus(Some(self.editor));
            }
            lsp.sync(tree, self.editor, &mut self.completion);
            self.update_status(tree, cx);
            return;
        }
        if let Some((db, file, rx, tx)) = self.pending_start.take() {
            let waker = cx.waker();
            thread::Builder::new()
                .name("analysis".into())
                .spawn(move || analysis_thread(db, file, rx, tx, waker))
                .expect("spawn analysis thread");
            tree.set_focus(Some(self.editor));
            self.sent_version = u64::MAX;
            if self.snapshot {
                self.send_if_changed(tree);
                let deadline = Instant::now() + std::time::Duration::from_secs(10);
                while self.workspace.is_none() && Instant::now() < deadline {
                    if let Ok(r) = self
                        .results
                        .recv_timeout(std::time::Duration::from_millis(50))
                    {
                        self.apply(tree, r);
                    }
                }
                let editor = self.editor(tree);
                if let Some(line) = editor.diagnostics().first().map(|d| d.line) {
                    let at = editor.buffer.line_col_to_char(line, 0);
                    editor.buffer.set_caret(at, false);
                    editor.scroll_y = (line as f32 - 6.0).max(0.0) * oxide_editor::LINE_HEIGHT;
                }
                // Type an identifier so the snapshot shows the completion
                // lookup too (the caret rect comes from a first layout).
                tree.layout(cx.size, cx.scale, &mut oxide_render::TextSystem::new());
                let editor = self.editor(tree);
                editor.buffer.insert("f12_");
                self.completion.sync(tree, self.editor);
                tree.invalidate_all();
            }
        }
        self.completion.sync(tree, self.editor);
        self.send_if_changed(tree);
        self.update_status(tree, cx);
    }

    fn wake(&mut self, tree: &mut WidgetTree, _cx: &mut Cx) {
        if let Some(lsp) = self.lsp.as_mut() {
            lsp.wake(tree, self.editor, &mut self.completion);
            return;
        }
        while let Ok(result) = self.results.try_recv() {
            self.apply(tree, result);
        }
    }
}

struct Ui {
    tree: WidgetTree,
    editor: WidgetId,
    split: WidgetId,
    project: WidgetId,
    status_left: WidgetId,
    status_right: WidgetId,
}

fn build_ui(editor: EditorView, project: FileTree) -> Ui {
    let pad = |h: f32, v: f32| oxide_ui::kit::taffy::Rect {
        left: LengthPercentage::length(h),
        right: LengthPercentage::length(h),
        top: LengthPercentage::length(v),
        bottom: LengthPercentage::length(v),
    };
    let mut tree = WidgetTree::new();
    let root = tree.add(
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            ..Default::default()
        })
        .background(theme::BG),
    );
    tree.set_root(root);
    // Project tool window | editor (⌘1 slides the tool window).
    let content = tree.add_child(
        root,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            flex_grow: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }),
    );
    let project = tree.add(TreeView::new(project));
    let editor = tree.add(editor);
    // Both in islands (D-108): every scroll and edit step checks that
    // blits never carry their rounded corners.
    let island = |t: &mut WidgetTree, child: WidgetId, bg| {
        let i = t.add(
            Panel::new(Style {
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                min_size: oxide_ui::kit::taffy::Size {
                    width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                    height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            })
            .background(bg)
            .island(oxide_ui::theme::ISLAND_RADIUS, oxide_ui::theme::SHELL),
        );
        t.append(i, child);
        i
    };
    // The Project tool window as the workbench has it (D-223): its title
    // over the rows with a progressive blur, and a blur at its foot; the
    // rows scroll under both.
    let project_panel = tree.add(Panel::new(Style {
        flex_grow: 1.0,
        flex_direction: FlexDirection::Column,
        position: oxide_ui::kit::taffy::Position::Relative,
        min_size: oxide_ui::kit::taffy::Size {
            width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }));
    tree.append(project_panel, project);
    if let Some(v) = tree.get_mut_quiet::<TreeView>(project) {
        v.set_inset_top(30.0);
        // The foot fades in and out, the scrollbar sharp over it (D-224).
        v.set_foot(
            28.0,
            16.0,
            theme::Paint::Faded(theme::BG, 0.6),
            theme::Paint::Faded(theme::BG, 0.25),
        );
    }
    {
        let zero = oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0);
        let header = tree.add_child(
            project_panel,
            Panel::new(Style {
                position: oxide_ui::kit::taffy::Position::Absolute,
                inset: oxide_ui::kit::taffy::Rect {
                    left: zero,
                    right: zero,
                    top: zero,
                    bottom: oxide_ui::kit::taffy::LengthPercentageAuto::auto(),
                },
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::auto(),
                    height: Dimension::length(30.0),
                },
                align_items: AlignItems::CENTER,
                padding: pad(12.0, 0.0),
                ..Default::default()
            })
            .backdrop_blur(16.0, theme::Paint::Faded(theme::BG, 0.6))
            .backdrop_overlay(theme::Paint::Faded(theme::BG, 0.25)),
        );
        tree.add_child(header, Label::new("Project").size(13.0).bold());
    }
    let project_island = island(&mut tree, project_panel, oxide_ui::theme::PANEL);
    let editor_island = island(&mut tree, editor, oxide_ui::theme::BG);
    let split = split_view(
        &mut tree,
        content,
        project_island,
        editor_island,
        260.0,
        120.0,
    );
    let status = tree.add_child(
        root,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::CENTER,
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(26.0),
            },
            padding: pad(12.0, 0.0),
            ..Default::default()
        })
        .background(theme::PANEL)
        .border(1.0, theme::BORDER)
        .labeled("Status bar"),
    );
    let status_left = tree.add_child(
        status,
        Label::new("")
            .color(theme::TEXT_MUTED)
            .size(12.0)
            .with_style(Style {
                flex_grow: 1.0,
                ..Default::default()
            }),
    );
    let status_right = tree.add_child(status, Label::new("").color(theme::TEXT_MUTED).size(12.0));
    Ui {
        tree,
        editor,
        split,
        project,
        status_left,
        status_right,
    }
}

fn main() {
    let mut path = None;
    let mut snapshot = None;
    let mut verify = false;
    let mut bench_drag = false;
    let mut bench_secs: Option<f32> = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--snapshot" => snapshot = args.next().map(PathBuf::from),
            "--verify-partial" => {
                verify = true;
                // Focus borders change at once (D-276).
                oxide_ui::kit::focus::set_instant(true);
            }
            "--bench-drag" => bench_drag = true,
            "--bench-slide" => {
                bench_secs = Some(args.next().and_then(|s| s.parse().ok()).unwrap_or(10.0))
            }
            _ => path = Some(PathBuf::from(a)),
        }
    }

    let mut files = corpus::generate(WORKSPACE_FILES);
    let text = match &path {
        Some(p) => std::fs::read_to_string(p).unwrap_or_else(|e| {
            eprintln!("can't read {}: {e}", p.display());
            std::process::exit(1)
        }),
        None if bench_secs.is_some() => {
            // 100k lines: the generated workspace, repeated.
            let mut t = String::new();
            let mut i = 0;
            while t.lines().count() < 100_000 {
                t.push_str(&files[i % files.len()].1);
                i += 1;
            }
            t
        }
        None => format!("{DEMO_HEADER}{}", files[0].1),
    };
    files[0].1 = text.clone();

    let mut editor = EditorView::new(
        &text,
        path.clone(),
        Box::new(oxide_lang_rust::highlight::rust_like),
    );
    // Start with the caret on the first function, below the header.
    if path.is_none() && bench_secs.is_none() {
        let line = DEMO_HEADER.lines().count() + 3;
        let at = editor.buffer.line_col_to_char(line, 4);
        editor.buffer.set_caret(at, false);
    }
    // The Project tool window shows the current directory, without the
    // folders IntelliJ excludes by default.
    let t0 = Instant::now();
    // The opened file's Cargo workspace, else the current directory.
    let cwd = path
        .as_deref()
        .and_then(|p| std::fs::canonicalize(p).ok())
        .and_then(|p| oxide_lang_rust::workspace_root(&p))
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let project = FileTree::scan_with(&cwd, &["target", ".git"])
        .unwrap_or_else(|_| FileTree::scan_with(std::path::Path::new("."), &[]).expect("scan"));
    eprintln!(
        "project: {} entries scanned in {:.1} ms; {} lines in the editor",
        project.nodes.len(),
        t0.elapsed().as_secs_f32() * 1000.0,
        text.lines().count()
    );
    let ui = build_ui(editor, project);
    if bench_drag {
        drag_bench(ui.tree, ui.editor);
        return;
    }
    if verify {
        let ok = verify::run(ui.tree, ui.editor, ui.project, ui.split);
        std::process::exit(if ok { 0 } else { 1 });
    }

    let db = RootDatabase::new(files);
    let file = db.workspace().files(&db)[0];
    let (edit_tx, edit_rx) = mpsc::channel();
    let (result_tx, result_rx) = mpsc::channel();
    let lsp_mode = path.as_deref().and_then(lsp::detect);
    if let Some(m) = &lsp_mode {
        eprintln!("analysis: rust-analyzer over LSP ({})", m.root_display());
    }
    let demo = Demo {
        lsp: lsp_mode,
        editor: ui.editor,
        split: ui.split,
        project: ui.project,
        bench: bench_secs.map(|secs| SlideBench {
            start: Instant::now(),
            secs,
            last_toggle: Instant::now(),
            toggles: 0,
            speed: 1200.0,
            direction: 1.0,
            skip: usize::MAX,
            measured_from: usize::MAX,
        }),
        status_left: ui.status_left,
        status_right: ui.status_right,
        edits: edit_tx,
        results: result_rx,
        pending_start: Some((db, file, edit_rx, result_tx)),
        sent_version: 0,
        diag_version: 0,
        analysis_ms: 0.0,
        compute_ms: 0.0,
        workspace: None,
        snapshot: snapshot.is_some(),
        completion: Completion::new(
            (0..WORKSPACE_FILES)
                .flat_map(|f| {
                    (0..corpus::FNS_PER_FILE)
                        .map(move |i| (corpus::fn_name(f, i), format!("fn · m{f}.rs")))
                })
                .collect(),
        ),
    };
    let title = match &path {
        Some(p) => format!("OxIDE — {}", p.display()),
        None => "OxIDE — editor demo".into(),
    };
    oxide_ui::run(
        KitWindow::new(title.clone(), ui.tree, demo),
        HostOptions {
            title,
            size: (1280.0, 860.0),
            frame: None,
            background: theme::BG.into(),
            snapshot,
            transparent_titlebar: false,
        },
    );
}

/// Headless check that the editor's precise damage is correct: after each
/// interaction, re-rendering only the damage over the previous frame must
/// match a from-scratch render exactly.
mod verify {
    use std::cell::{Cell, RefCell};
    use std::ops::Range;
    use std::rc::Rc;

    use oxide_editor::{EditorDiagnostic, EditorView, LineStyles, Scopes, SpanStyle};
    use oxide_syntax::{Rope, SyntaxDoc};

    /// The workbench's colour path (D-077), synchronously: the editor pulls
    /// colours for the rows it draws; a re-parse repaints the rows it
    /// changed.
    struct Colors(Rc<RefCell<SyntaxDoc>>);

    /// A grammar span and the test styles it gets: (italic, underline,
    /// strikethrough).
    type Mark = (Range<usize>, (bool, bool, bool));

    /// Blocks for sticky headers (D-141), from the same tree.
    struct Blocks(Rc<RefCell<SyntaxDoc>>);

    impl Scopes for Blocks {
        fn scopes_at(&self, rope: &Rope, line: usize) -> Vec<(usize, usize)> {
            self.0.borrow().scopes_at(rope, line)
        }

        fn blocks_in(&self, rope: &Rope, lines: std::ops::Range<usize>) -> Vec<(usize, usize)> {
            self.0.borrow().blocks_in(rope, lines)
        }

        fn doc_blocks_in(
            &self,
            rope: &Rope,
            lines: std::ops::Range<usize>,
        ) -> Vec<(usize, usize, String)> {
            self.0.borrow().doc_blocks_in(rope, lines)
        }
    }

    impl LineStyles for Colors {
        fn line_styles(
            &self,
            rope: &Rope,
            rows: Range<usize>,
        ) -> Vec<Vec<(Range<usize>, SpanStyle)>> {
            // Injected layers too (D-080), merged as the workbench does.
            let doc = self.0.borrow();
            let n = rows.len();
            let mut layers = doc.highlight_layers(rope, rows);
            // Exercise styled text in every step (D-079): italic types,
            // underlined and struck-through functions.
            let base = layers.remove(0);
            let names = base.grammar.capture_names();
            let marks: Vec<Vec<Mark>> = base
                .rows
                .iter()
                .map(|l| {
                    l.iter()
                        .map(|s| {
                            let name = names[s.capture as usize];
                            (
                                s.bytes.clone(),
                                (
                                    name.starts_with("type"),
                                    name.starts_with("function"),
                                    name == "function.macro",
                                ),
                            )
                        })
                        .collect()
                })
                .collect();
            layers.insert(0, base);
            oxide_workbench::syntax_theme::layer_styles(layers, n)
                .into_iter()
                .zip(marks)
                .map(|(line, marks)| {
                    line.into_iter()
                        .map(|(r, h)| {
                            let mut style = h.span_style();
                            if let Some((_, (i, u, st))) = marks
                                .iter()
                                .find(|(m, _)| m.start <= r.start && r.end <= m.end)
                            {
                                style.italic |= i;
                                style.underline |= u;
                                style.strikethrough |= st;
                            }
                            (r, style)
                        })
                        .collect()
                })
                .collect()
        }
    }

    /// Re-parse after an edit and repaint the rows whose colours changed.
    /// Returns how many rows that was.
    fn reparse(t: &mut WidgetTree, editor: WidgetId, doc: &Rc<RefCell<SyntaxDoc>>) -> usize {
        let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
        let changes = e.buffer.take_changes();
        let rows = doc.borrow_mut().edit(&changes, &e.buffer.rope());
        let n = rows.len();
        let r = e.rows_rect(rows.clone());
        if std::env::var_os("VERIFY_SYNTAX_DEBUG").is_some() {
            eprintln!(
                "  reparse rows {rows:?} visible {:?} scroll {} → rect {r:?}",
                e.visible_lines(),
                e.scroll_y
            );
        }
        t.invalidate(r);
        // As the workbench does: the rows whose styles really changed.
        let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
        for r in e.restyle() {
            t.invalidate(r);
        }
        n
    }

    /// The first visible line that starts a function with `room` visible
    /// lines below it (else the first that starts one).
    fn code_line_with_room(t: &mut WidgetTree, editor: WidgetId, room: usize) -> usize {
        let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
        let rows = e.visible_lines();
        let starts = |l: usize| {
            let text = e.buffer.line(l);
            let text = text.trim_start();
            text.starts_with("pub fn ") || text.starts_with("fn ")
        };
        rows.clone()
            .find(|&l| starts(l) && l + room < rows.end)
            .unwrap_or_else(|| code_line(t, editor))
    }

    /// The first visible line that starts a function (real code, not a
    /// comment).
    fn code_line(t: &mut WidgetTree, editor: WidgetId) -> usize {
        let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
        let rows = e.visible_lines();
        rows.clone()
            .find(|&l| {
                e.buffer.line(l).trim_start().starts_with("pub fn ")
                    || e.buffer.line(l).trim_start().starts_with("fn ")
            })
            .unwrap_or(rows.start)
    }
    use oxide_render::{GpuContext, Rect, Renderer, Scene, TextSystem};
    use oxide_ui::kit::{Event, WidgetId, WidgetTree};
    use oxide_ui::theme;
    use winit::event::{Ime, MouseButton};

    pub fn run(mut tree: WidgetTree, editor: WidgetId, project: WidgetId, split: WidgetId) -> bool {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let gpu = pollster::block_on(GpuContext::new(instance, None));
        let mut text = TextSystem::new();
        let mut renderer = Renderer::new(&gpu, wgpu::TextureFormat::Bgra8Unorm, &text);
        let mut scene = Scene::new(2.0);
        let (logical, scale, px) = ((1280.0, 860.0), 2.0f32, (2560u32, 1720u32));
        let (incremental, inc_view) = renderer.create_target(&gpu, px);
        let (reference, ref_view) = renderer.create_target(&gpu, px);
        let (scratch, _) = renderer.create_target(&gpu, px);

        tree.set_focus(Some(editor));
        tree.layout(logical, scale, &mut text);
        scene.clear(scale);
        assert_eq!(
            tree.paint(&mut scene, &mut text),
            None,
            "first paint is full"
        );
        renderer.render_region(
            &gpu,
            &scene,
            &mut text,
            &inc_view,
            Some(&incremental),
            px,
            Some(theme::BG.get()),
            None,
        );

        // Menu validation runs after every event (D-057): measure it.
        {
            let bar = oxide_ui::kit::MenuBar::standard("OxIDE");
            let menu_actions = bar.actions();
            let n = 10_000;
            let t = std::time::Instant::now();
            let mut enabled = 0;
            for _ in 0..n {
                enabled = menu_actions
                    .iter()
                    .filter(|a| tree.validate_action(a).is_some())
                    .count();
            }
            println!(
                "menu validation: {} items ({enabled} enabled), {:.2} µs per event",
                menu_actions.len(),
                t.elapsed().as_secs_f64() * 1e6 / n as f64
            );
        }

        let ef = tree.frame(editor);
        let line_y = move |line: f32| ef.y + (line + 0.5) * oxide_editor::LINE_HEIGHT;
        let diag = |line, start, end| EditorDiagnostic {
            runtime: false,
            look: Default::default(),
            line,
            start,
            end,
            message: format!("Problem on line {}", line + 1),
            error: true,
        };

        let items = |n: usize| -> Vec<oxide_ui::kit::widgets::PopupItem> {
            (0..n)
                .map(|i| oxide_ui::kit::widgets::PopupItem {
                    label: format!("f12_{i}"),
                    detail: format!("fn · m{}.rs", 12 + i),
                    ..Default::default()
                })
                .collect()
        };
        let popup_ids: std::rc::Rc<std::cell::Cell<Option<(WidgetId, WidgetId)>>> =
            Default::default();
        let (p1, p2, p3, p4, p5) = (
            popup_ids.clone(),
            popup_ids.clone(),
            popup_ids.clone(),
            popup_ids.clone(),
            popup_ids.clone(),
        );
        type Step = Box<dyn Fn(&mut WidgetTree)>;
        let steps: Vec<(&str, Step)> = vec![
            (
                "type",
                Box::new(|t: &mut WidgetTree| {
                    t.key_event(&Event::Ime(Ime::Commit("let x = 1;".into())));
                }),
            ),
            (
                "click caret elsewhere",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_down((ef.x + 200.0, line_y(20.0)), MouseButton::Left, 1);
                    t.mouse_up((ef.x + 200.0, line_y(20.0)), MouseButton::Left);
                }),
            ),
            (
                "drag-select 3 lines",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_down((ef.x + 120.0, line_y(22.0)), MouseButton::Left, 1);
                    t.mouse_moved((ef.x + 300.0, line_y(25.0)));
                    t.mouse_up((ef.x + 300.0, line_y(25.0)), MouseButton::Left);
                }),
            ),
            // Rounded selections (D-245): a row's corners follow its
            // neighbours', so the smallest changes and a one-row scroll.
            (
                "selection: ⇧← a char",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_LEFT_SEL);
                }),
            ),
            (
                "selection: ⇧→ a char",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_RIGHT_SEL);
                }),
            ),
            (
                "selection: ⇧↓ a row",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_DOWN_SEL);
                }),
            ),
            (
                "selection: ⇧↑ a row",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_UP_SEL);
                }),
            ),
            (
                "selection: scroll a row",
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll((ef.x + 200.0, ef.y + 200.0), 0.0, 20.0, true);
                }),
            ),
            (
                "selection: scroll back",
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll((ef.x + 200.0, ef.y + 200.0), 0.0, -20.0, true);
                }),
            ),
            // Editing essentials (D-251): lines moving, case, a bookmark
            // and lines joining, each a small step.
            (
                "essentials: move line down",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_LINE_DOWN);
                }),
            ),
            (
                "essentials: move line up",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_LINE_UP);
                }),
            ),
            (
                "essentials: toggle case",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::TOGGLE_CASE);
                }),
            ),
            (
                "essentials: bookmark a line",
                Box::new(move |t: &mut WidgetTree| {
                    let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                    let line = e.buffer.char_to_line_col(e.buffer.caret()).0;
                    for r in e.set_bookmarks(vec![(line, None)]) {
                        t.invalidate(r);
                    }
                }),
            ),
            (
                "essentials: the bookmark gets a mnemonic",
                Box::new(move |t: &mut WidgetTree| {
                    let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                    let line = e.buffer.char_to_line_col(e.buffer.caret()).0;
                    for r in e.set_bookmarks(vec![(line, Some('3'))]) {
                        t.invalidate(r);
                    }
                }),
            ),
            (
                "essentials: the bookmark moves with its line",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_LINE_DOWN);
                }),
            ),
            (
                "essentials: join lines",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::JOIN_LINES);
                }),
            ),
            (
                "essentials: undo the join",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::UNDO);
                }),
            ),
            (
                "newline (lines shift)",
                Box::new(|t: &mut WidgetTree| {
                    t.key_event(&Event::Ime(Ime::Commit("\n".into())));
                }),
            ),
            (
                "IME preedit",
                Box::new(|t: &mut WidgetTree| {
                    t.key_event(&Event::Ime(Ime::Preedit("にほ".into(), Some((6, 6)))));
                }),
            ),
            (
                "IME commit",
                Box::new(|t: &mut WidgetTree| {
                    t.key_event(&Event::Ime(Ime::Commit("日本".into())));
                }),
            ),
            (
                "diagnostics arrive",
                Box::new(move |t: &mut WidgetTree| {
                    let rects = t
                        .get_mut_quiet::<EditorView>(editor)
                        .unwrap()
                        .set_diagnostics(vec![diag(16, 4, 12), diag(28, 8, 20)]);
                    for r in rects {
                        t.invalidate(r);
                    }
                }),
            ),
            (
                "hover a squiggle",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_moved((ef.x + 80.0 + 6.0 * 8.0, line_y(28.0)));
                }),
            ),
            (
                "move away",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_moved((ef.x + 600.0, line_y(5.0)));
                }),
            ),
            (
                "diagnostics change",
                Box::new(move |t: &mut WidgetTree| {
                    let rects = t
                        .get_mut_quiet::<EditorView>(editor)
                        .unwrap()
                        .set_diagnostics(vec![diag(28, 8, 20)]);
                    for r in rects {
                        t.invalidate(r);
                    }
                }),
            ),
            (
                "wheel scroll down 7.3 lines",
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll(
                        (ef.x + 300.0, line_y(10.0)),
                        0.0,
                        7.3 * oxide_editor::LINE_HEIGHT,
                        true,
                    );
                }),
            ),
            (
                "wheel scroll up 2.6 lines",
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll(
                        (ef.x + 300.0, line_y(10.0)),
                        0.0,
                        -2.6 * oxide_editor::LINE_HEIGHT,
                        true,
                    );
                }),
            ),
            (
                "click, then newline (blit)",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_down((ef.x + 400.0, line_y(12.0)), MouseButton::Left, 1);
                    t.mouse_up((ef.x + 400.0, line_y(12.0)), MouseButton::Left);
                    t.key_event(&Event::Ime(Ime::Commit("\n".into())));
                }),
            ),
            (
                "show completion popup",
                Box::new(move |t: &mut WidgetTree| {
                    use oxide_ui::kit::widgets::{Popup, PopupList};
                    let anchor =
                        oxide_render::Rect::new(ef.x + 200.0, line_y(8.0) - 10.0, 2.0, 20.0);
                    let popup = t.show_overlay(
                        Popup::default(),
                        anchor,
                        oxide_ui::kit::OverlayOptions {
                            takes_keys_first: true,
                            ..Default::default()
                        },
                    );
                    let mut list = PopupList::new(items(30), 3);
                    list.overlay = Some(popup);
                    let list = t.add_child(popup, list);
                    p1.set(Some((popup, list)));
                }),
            ),
            (
                "refilter (popup shrinks)",
                Box::new(move |t: &mut WidgetTree| {
                    let (_, list) = p2.get().unwrap();
                    t.get_mut::<oxide_ui::kit::widgets::PopupList>(list)
                        .unwrap()
                        .set_items(items(3), 4);
                }),
            ),
            (
                "move popup",
                Box::new(move |t: &mut WidgetTree| {
                    let (popup, _) = p3.get().unwrap();
                    t.move_overlay(
                        popup,
                        oxide_render::Rect::new(ef.x + 260.0, line_y(9.0) - 10.0, 2.0, 20.0),
                    );
                }),
            ),
            (
                "popup: ↓ ↓ (moveDown action)",
                Box::new(|t: &mut WidgetTree| {
                    let a = oxide_ui::kit::actions::MOVE_DOWN;
                    t.perform_action(&a);
                    t.perform_action(&a);
                }),
            ),
            (
                "click item (accept, close)",
                Box::new(move |t: &mut WidgetTree| {
                    let (_, list) = p4.get().unwrap();
                    let f = t.frame(list);
                    t.mouse_down((f.x + 20.0, f.y + 5.0), MouseButton::Left, 1);
                    t.mouse_up((f.x + 20.0, f.y + 5.0), MouseButton::Left);
                    assert!(t.overlays().is_empty(), "accept closes the popup");
                }),
            ),
            (
                "editor: ↓ ⇧↓ (actions)",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_DOWN);
                    t.perform_action(&oxide_ui::kit::actions::MOVE_DOWN_SEL);
                }),
            ),
            (
                "reopen + outside click",
                Box::new(move |t: &mut WidgetTree| {
                    use oxide_ui::kit::widgets::{Popup, PopupList};
                    let anchor =
                        oxide_render::Rect::new(ef.x + 300.0, line_y(20.0) - 10.0, 2.0, 20.0);
                    let popup = t.show_overlay(Popup::default(), anchor, Default::default());
                    let list = t.add_child(popup, PopupList::new(items(5), 3));
                    p5.set(Some((popup, list)));
                }),
            ),
            (
                "outside click dismisses",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_down((ef.x + 700.0, line_y(3.0)), MouseButton::Left, 1);
                    t.mouse_up((ef.x + 700.0, line_y(3.0)), MouseButton::Left);
                    assert!(t.overlays().is_empty());
                }),
            ),
            (
                "find action: open",
                Box::new(move |t: &mut WidgetTree| {
                    use oxide_ui::kit::widgets::find_action;
                    use oxide_ui::kit::{ActionRegistry, Keymap};
                    let restore = t.focused();
                    let entries = find_action::entries(
                        &ActionRegistry::standard(),
                        &Keymap::default_macos(),
                        |a| t.validate_action(a).is_some(),
                    );
                    find_action::open(t, entries, ef.w, restore);
                }),
            ),
            (
                "find action: type \"dup\"",
                Box::new(|t: &mut WidgetTree| {
                    t.key_event(&Event::Ime(Ime::Commit("dup".into())));
                }),
            ),
            (
                "find action: ↵ (duplicates)",
                Box::new(move |t: &mut WidgetTree| {
                    let before = t
                        .get_mut_quiet::<EditorView>(editor)
                        .unwrap()
                        .buffer
                        .line_count();
                    t.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
                    // The window runs what Find Action dispatched.
                    for a in t.take_pending_actions() {
                        t.perform_action(&a);
                    }
                    let after = t
                        .get_mut_quiet::<EditorView>(editor)
                        .unwrap()
                        .buffer
                        .line_count();
                    assert_eq!(after, before + 1, "Duplicate Line ran in the editor");
                    assert_eq!(t.focused(), Some(editor), "focus came back");
                }),
            ),
            (
                "find action: reopen, ⎋",
                Box::new(move |t: &mut WidgetTree| {
                    use oxide_ui::kit::widgets::find_action;
                    use oxide_ui::kit::{ActionRegistry, Keymap};
                    let entries = find_action::entries(
                        &ActionRegistry::standard(),
                        &Keymap::default_macos(),
                        |_| true,
                    );
                    let restore = t.focused();
                    find_action::open(t, entries, ef.w, restore);
                    t.perform_action(&oxide_ui::kit::actions::CANCEL);
                    assert!(t.overlays().is_empty());
                }),
            ),
            (
                "join line (blit up)",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_down((ef.x + 300.0, line_y(18.0)), MouseButton::Left, 3);
                    t.mouse_up((ef.x + 300.0, line_y(18.0)), MouseButton::Left);
                    t.key_event(&Event::Ime(Ime::Commit(String::new())));
                }),
            ),
        ];
        // tree-sitter colours (D-077): opening a block comment recolours
        // the rows below the edit, which the editor's own damage doesn't
        // cover; the re-parse's changed rows must.
        let syntax: Rc<RefCell<Option<Rc<RefCell<SyntaxDoc>>>>> = Rc::default();
        let mut steps = steps;
        {
            let syntax = syntax.clone();
            steps.push((
                "tree-sitter colours on",
                Box::new(move |t: &mut WidgetTree| {
                    let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                    e.buffer.track_changes();
                    // Rust's and Markdown's grammars, with injections
                    // (D-080).
                    let langs: Vec<Box<dyn oxide_workbench::language::Language>> = vec![
                        Box::new(oxide_lang_rust::Rust),
                        Box::new(oxide_lang_markdown::Markdown),
                    ];
                    let grammars: Vec<_> = oxide_workbench::language::contributions(&langs)
                        .grammars
                        .into_iter()
                        .map(|g| (g.names, std::sync::Arc::new((g.make)().unwrap())))
                        .collect();
                    let rust = grammars[0].1.clone();
                    let languages = oxide_syntax::Languages::new(move |name| {
                        grammars
                            .iter()
                            .find(|(names, _)| names.contains(&name))
                            .map(|(_, g)| g.clone())
                    });
                    let doc = Rc::new(RefCell::new(SyntaxDoc::new(
                        rust,
                        &languages,
                        &e.buffer.rope(),
                    )));
                    e.set_line_styles(Rc::new(Colors(doc.clone())));
                    e.set_scopes(Rc::new(Blocks(doc.clone())));
                    *syntax.borrow_mut() = Some(doc);
                    let f = t.frame(editor);
                    t.invalidate(f);
                }),
            ));
        }
        // The line `/*` went on, for `*/` three lines later.
        let opened: Rc<Cell<usize>> = Rc::default();
        for (name, text) in [
            ("type `/*` (recolours rows below)", "/*"),
            ("close it: `*/`", "*/"),
        ] {
            let syntax = syntax.clone();
            let opened = opened.clone();
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    // `/*` at the start of a function: everything below
                    // becomes comment; `*/` three lines below it ends it
                    // (typing may have scrolled the view, so not three
                    // below the first function in view).
                    // With room below for `*/` three lines on: the view's
                    // last rows are under its horizontal scrollbar.
                    // Three lines on, if they're in view (not under the
                    // view's bottom edge); else on the same line.
                    let visible_end = t
                        .get_mut_quiet::<EditorView>(editor)
                        .unwrap()
                        .visible_lines()
                        .end;
                    let line = if text == "*/" {
                        if opened.get() + 5 < visible_end {
                            opened.get() + 3
                        } else {
                            opened.get()
                        }
                    } else {
                        let l = code_line_with_room(t, editor, 6);
                        opened.set(l);
                        l
                    };
                    // Click into the row, as a user would (the editor
                    // repaints the row the caret leaves).
                    let row = t
                        .get_mut_quiet::<EditorView>(editor)
                        .unwrap()
                        .rows_rect(line..line + 1);
                    // `*/` on the line `/*` went on: right after it, where
                    // the caret is (`/**/`, the code around it intact).
                    if !(text == "*/" && line == opened.get()) {
                        let p = (ef.x + 120.0, row.y + row.h / 2.0);
                        t.mouse_down(p, MouseButton::Left, 1);
                        t.mouse_up(p, MouseButton::Left);
                    }
                    t.key_event(&Event::Ime(Ime::Commit(text.into())));
                    let doc = syntax.borrow().clone().unwrap();
                    let rows = reparse(t, editor, &doc);
                    assert!(rows > 3, "{text} recolours the rows below it ({rows} rows)");
                }),
            ));
        }
        // Injections (D-080): Markdown emphasis typed into a doc comment
        // repaints the doc block only.
        {
            let syntax = syntax.clone();
            steps.push((
                "type `*very* ` in a doc comment",
                Box::new(move |t: &mut WidgetTree| {
                    let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                    let line = e
                        .visible_lines()
                        .find(|&l| e.buffer.line(l).trim_start().starts_with("/// "))
                        .expect("a doc comment on screen");
                    let row = e.rows_rect(line..line + 1);
                    let p = (ef.x + 120.0, row.y + row.h / 2.0);
                    t.mouse_down(p, MouseButton::Left, 1);
                    t.mouse_up(p, MouseButton::Left);
                    // Just after the line's `/// `.
                    t.perform_action(&oxide_ui::kit::actions::MOVE_TO_BEGINNING_OF_LINE);
                    for _ in 0..4 {
                        t.perform_action(&oxide_ui::kit::actions::MOVE_RIGHT);
                    }
                    t.key_event(&Event::Ime(Ime::Commit("*very* ".into())));
                    let doc = syntax.borrow().clone().unwrap();
                    reparse(t, editor, &doc);
                    let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                    let text = e.buffer.line(line);
                    assert!(text.contains("/// *very* "), "typed into the doc: {text:?}");
                }),
            ));
        }
        {
            let syntax = syntax.clone();
            steps.push((
                "undo it",
                Box::new(move |t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::UNDO);
                    let doc = syntax.borrow().clone().unwrap();
                    reparse(t, editor, &doc);
                }),
            ));
        }
        {
            let syntax = syntax.clone();
            steps.push((
                "undo both (colours restored)",
                Box::new(move |t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::UNDO);
                    t.perform_action(&oxide_ui::kit::actions::UNDO);
                    let doc = syntax.borrow().clone().unwrap();
                    reparse(t, editor, &doc);
                }),
            ));
        }
        // ⌘ over a word underlines it as a link (D-082); moving to the
        // next word moves the underline; releasing ⌘ clears it.
        for (name, x, cmd) in [
            // (+14: the fold markers' column, D-212.)
            ("⌘-hover a word (link underline)", 142.0, true),
            ("⌘-hover the next word", 182.0, true),
            ("move without ⌘ (underline gone)", 183.0, false),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    t.set_modifiers(if cmd {
                        winit::keyboard::ModifiersState::SUPER
                    } else {
                        winit::keyboard::ModifiersState::empty()
                    });
                    t.mouse_moved((ef.x + x, line_y(8.0)));
                    t.set_modifiers(winit::keyboard::ModifiersState::empty());
                    // The workbench asks the language server; here every
                    // word resolves.
                    let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                    if let Some(at) = e.link_probe()
                        && let Some(r) = e.confirm_link(at)
                    {
                        t.invalidate(r);
                    }
                    let link = t.get_mut_quiet::<EditorView>(editor).unwrap().link();
                    assert_eq!(link.is_some(), cmd, "{name}: {link:?}");
                }),
            ));
        }
        // Snippet completion (D-083): tab stops outlined; typing into one,
        // Tab to the next, Escape ends it. Each step repaints only its row.
        let sx = syntax.clone();
        steps.push((
            "complete with a snippet (tab stops)",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let c = e.buffer.caret();
                let rects =
                    e.apply_completion(c..c, "f(${1:first}, ${2:second})$0", true, Vec::new());
                for r in rects {
                    t.invalidate(r);
                }
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
            }),
        ));
        let sx = syntax.clone();
        steps.push((
            "type into the placeholder",
            Box::new(move |t: &mut WidgetTree| {
                t.key_event(&Event::Ime(Ime::Commit("x".into())));
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
            }),
        ));
        steps.push((
            "Tab to the next stop",
            Box::new(|t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::INSERT_TAB);
            }),
        ));
        steps.push((
            "Escape ends the snippet",
            Box::new(|t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::CANCEL);
            }),
        ));
        // A fix or import far above the caret (D-095), then ⌘Z: the undo
        // changes lines the caret isn't on, which must repaint (they once
        // kept their old text). No re-parse here: its repaint hid the bug.
        steps.push((
            "a fix above the caret (two lines added)",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                // The caret well below the edit, as when fixing an import.
                let caret = e.buffer.line_col_to_char(15, 4);
                e.buffer.set_caret(caret, false);
                let at = e.buffer.line_col_to_char(1, 0);
                for r in e.apply_edits_keeping_caret(vec![(at..at, "use a;\n\n".to_string())]) {
                    t.invalidate(r);
                }
            }),
        ));
        steps.push((
            "undo it (lines above the caret move back)",
            Box::new(move |t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::UNDO);
            }),
        ));
        steps.push((
            "a fix above the caret (same line count)",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                // The caret well below the edit, as when fixing an import.
                let caret = e.buffer.line_col_to_char(15, 4);
                e.buffer.set_caret(caret, false);
                let at = e.buffer.line_col_to_char(9, 0); // on screen
                // Replace a character (same length: the stale colours stay put).
                for r in e.apply_edits_keeping_caret(vec![(at..at + 1, "#".to_string())]) {
                    t.invalidate(r);
                }
            }),
        ));
        steps.push((
            "undo it (that line repaints)",
            Box::new(move |t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::UNDO);
            }),
        ));
        // Inlay hints (D-101): appearing on two rows, the caret stepping
        // across one a character at a time, typing at one, then gone.
        // Only the rows involved repaint.
        steps.push((
            "inlay hints appear",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let a = e.buffer.line_col_to_char(20, 9);
                let b = e.buffer.line_col_to_char(21, 4);
                let rects = e.set_inlays(vec![
                    oxide_editor::Inlay {
                        at: a,
                        label: ": Vec<u32>".into(),
                        before_next: false,
                        pad_left: false,
                        pad_right: false,
                    },
                    oxide_editor::Inlay {
                        at: b,
                        label: "input:".into(),
                        before_next: true,
                        pad_left: false,
                        pad_right: true,
                    },
                ]);
                assert_eq!(rects.len(), 2, "two rows");
                for r in rects {
                    t.invalidate(r);
                }
            }),
        ));
        steps.push((
            "caret to just before a hint",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let at = e.buffer.line_col_to_char(20, 8);
                e.buffer.set_caret(at, false);
                let f = t.frame(editor);
                t.invalidate(f); // setup: everything
            }),
        ));
        for name in ["caret steps up to the hint", "caret steps past the hint"] {
            steps.push((
                name,
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_RIGHT);
                }),
            ));
        }
        let sx = syntax.clone();
        steps.push((
            "type at a hint (it moves along)",
            Box::new(move |t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::MOVE_LEFT);
                t.key_event(&Event::Ime(Ime::Commit("q".into())));
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
            }),
        ));
        steps.push((
            "inlay hints gone",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                for r in e.set_inlays(Vec::new()) {
                    t.invalidate(r);
                }
            }),
        ));
        // Hints over lines (D-481): their rows appearing, a count landing
        // on one in view (only its row repaints) and on one out of view
        // (nothing does, D-1798680518), then gone.
        for (name, seen, unseen, repaints) in [
            ("hints over lines appear", Some(""), "", 1),
            ("a hint's count lands", Some("3 usages"), "", 1),
            ("a hint's count changes", Some("12 usages"), "", 1),
            ("a count lands out of view", Some("12 usages"), "1 usage", 0),
            ("hints over lines gone", None, "", 1),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                    let near = e.visible_lines().start + 5;
                    let far = e.buffer.line_count() - 1;
                    assert!(!e.visible_lines().contains(&far));
                    let part = |text: &str| {
                        vec![oxide_editor::HintPart {
                            text: text.into(),
                            icon: None,
                        }]
                    };
                    let hints =
                        seen.map_or(Vec::new(), |s| vec![(near, part(s)), (far, part(unseen))]);
                    let rects = e.set_line_hints(hints);
                    assert_eq!(rects.len(), repaints, "{name}");
                    for r in rects {
                        t.invalidate(r);
                    }
                }),
            ));
        }
        // The maintainer's report (D-067): runs of single-character caret and
        // selection steps along a line, one frame each.
        steps.push((
            "click mid-line for the runs",
            Box::new(move |t: &mut WidgetTree| {
                t.mouse_down((ef.x + 120.0, line_y(8.0)), MouseButton::Left, 1);
                t.mouse_up((ef.x + 120.0, line_y(8.0)), MouseButton::Left);
            }),
        ));
        for _ in 0..20 {
            steps.push((
                "shift+right (run of 20)",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_RIGHT_SEL);
                }),
            ));
        }
        for _ in 0..20 {
            steps.push((
                "right (run of 20)",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_RIGHT);
                }),
            ));
        }
        for _ in 0..10 {
            steps.push((
                "left (run of 10)",
                Box::new(|t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_LEFT);
                }),
            ));
        }

        // Sticky headers (D-141): fixed over scrolled rows, so blits must
        // never carry them. The smallest moves too. Most steps must land
        // where headers show (checked after the run).
        let with_headers = Rc::new(std::cell::Cell::new(0usize));
        for (name, dy) in [
            ("sticky: scroll into a block (900 px)", 900.0),
            ("sticky: scroll 1 px", 1.0),
            ("sticky: scroll 7 px", 7.0),
            ("sticky: scroll a row", 20.0),
            ("sticky: scroll 333 px", 333.0),
            ("sticky: scroll 3 px back", -3.0),
            ("sticky: scroll 400 px back", -400.0),
        ] {
            steps.push((name, {
                let with_headers = with_headers.clone();
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll((ef.x + 200.0, ef.y + 200.0), 0.0, dy, true);
                    let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                    if !e.sticky_lines().is_empty() {
                        with_headers.set(with_headers.get() + 1);
                    }
                })
            }));
        }

        // The minimap (D-147): shown, then the smallest scrolls, typing,
        // a new line, a slider drag and a press in it; then hidden.
        steps.push((
            "minimap on",
            Box::new(move |t: &mut WidgetTree| {
                t.get_mut::<EditorView>(editor).unwrap().set_minimap(true);
            }),
        ));
        for (name, dy) in [
            ("minimap: scroll 1 px", 1.0),
            ("minimap: scroll a row", 20.0),
            ("minimap: scroll 500 px", 500.0),
            ("minimap: scroll 3 px back", -3.0),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll((ef.x + 200.0, ef.y + 200.0), 0.0, dy, true);
                }),
            ));
        }
        // Edits re-parse, as the workbench applies them to the tree.
        let sx = syntax.clone();
        steps.push((
            "minimap: type a character",
            Box::new(move |t: &mut WidgetTree| {
                t.key_event(&Event::Ime(Ime::Commit("x".into())));
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
            }),
        ));
        let sx = syntax.clone();
        steps.push((
            "minimap: a new line",
            Box::new(move |t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
            }),
        ));
        steps.push((
            "minimap: drag the slider 1 px",
            Box::new(move |t: &mut WidgetTree| {
                // The track is the right 12 px; the minimap left of it.
                let x = ef.x + ef.w - 12.0 - 50.0;
                t.mouse_down((x, ef.y + 10.0), MouseButton::Left, 1);
                t.mouse_moved((x, ef.y + 11.0));
            }),
        ));
        steps.push((
            "minimap: drag it 40 px",
            Box::new(move |t: &mut WidgetTree| {
                let x = ef.x + ef.w - 12.0 - 50.0;
                t.mouse_moved((x, ef.y + 51.0));
                t.mouse_up((x, ef.y + 51.0), MouseButton::Left);
            }),
        ));
        steps.push((
            "minimap: press near the bottom",
            Box::new(move |t: &mut WidgetTree| {
                let x = ef.x + ef.w - 12.0 - 50.0;
                t.mouse_down((x, ef.y + ef.h - 20.0), MouseButton::Left, 1);
                t.mouse_up((x, ef.y + ef.h - 20.0), MouseButton::Left);
            }),
        ));
        steps.push((
            "minimap off",
            Box::new(move |t: &mut WidgetTree| {
                t.get_mut::<EditorView>(editor).unwrap().set_minimap(false);
            }),
        ));

        // The lens over the scrollbar (S23): shown, moved a pixel and
        // more, gone with a scroll under it and off the bar.
        let bar_x = ef.x + ef.w - 5.0;
        steps.push((
            "lens: over the scrollbar",
            Box::new(move |t: &mut WidgetTree| {
                t.mouse_moved((bar_x, ef.y + 200.0));
            }),
        ));
        steps.push((
            "lens: 1 px down",
            Box::new(move |t: &mut WidgetTree| {
                t.mouse_moved((bar_x, ef.y + 201.0));
            }),
        ));
        steps.push((
            "lens: 40 px down",
            Box::new(move |t: &mut WidgetTree| {
                t.mouse_moved((bar_x, ef.y + 241.0));
            }),
        ));
        steps.push((
            "lens: a scroll under it",
            Box::new(move |t: &mut WidgetTree| {
                t.scroll((bar_x, ef.y + 241.0), 0.0, 20.0, true);
            }),
        ));
        steps.push((
            "lens: back on the bar, then off it",
            Box::new(move |t: &mut WidgetTree| {
                t.mouse_moved((bar_x, ef.y + 150.0));
                t.mouse_moved((ef.x + 300.0, ef.y + 150.0));
            }),
        ));

        // Git change markers (D-152): set on rows in view, moved down a
        // row by a new line above them, then cleared.
        steps.push((
            "change markers appear",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let first = e.visible_lines().start;
                let rects = e.set_change_markers(vec![
                    oxide_editor::ChangeMarker {
                        lines: first + 3..first + 5,
                        kind: oxide_editor::ChangeKind::Modified,
                        staged: false,
                        whitespace: false,
                    },
                    oxide_editor::ChangeMarker {
                        lines: first + 8..first + 9,
                        kind: oxide_editor::ChangeKind::Added,
                        staged: false,
                        whitespace: false,
                    },
                    oxide_editor::ChangeMarker {
                        lines: first + 12..first + 12,
                        kind: oxide_editor::ChangeKind::Deleted,
                        staged: false,
                        whitespace: false,
                    },
                ]);
                for r in rects {
                    t.invalidate(r);
                }
            }),
        ));
        let sx = syntax.clone();
        steps.push((
            "a new line above the markers",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let first = e.visible_lines().start;
                let at = e.buffer.line_col_to_char(first + 1, 0);
                e.buffer.set_caret(at, false);
                t.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
            }),
        ));
        steps.push((
            "change markers cleared",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                for r in e.set_change_markers(Vec::new()) {
                    t.invalidate(r);
                }
            }),
        ));
        // Blame annotations (D-156): shown (the gutter widens), scrolled a
        // pixel, typed beside, hidden.
        steps.push((
            "annotations on",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let n = e.buffer.line_count();
                let labels = (0..n)
                    .map(|l| (l % 7 != 3).then(|| format!("2{}/11/2026 Sam", l % 10)))
                    .collect();
                if e.set_annotations(Some(labels)) {
                    let f = t.frame(editor);
                    t.invalidate(f);
                }
            }),
        ));
        steps.push((
            "annotations: scroll 1 px",
            Box::new(move |t: &mut WidgetTree| {
                t.scroll((ef.x + 300.0, ef.y + 200.0), 0.0, 1.0, true);
            }),
        ));
        let sx = syntax.clone();
        steps.push((
            "annotations: type a character",
            Box::new(move |t: &mut WidgetTree| {
                t.key_event(&Event::Ime(Ime::Commit("z".into())));
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
            }),
        ));
        steps.push((
            "annotations off",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                if e.set_annotations(None) {
                    let f = t.frame(editor);
                    t.invalidate(f);
                }
            }),
        ));
        // Font settings (D-160): a bigger font and taller lines, a 1 px
        // scroll in them, then back.
        for (name, size, line) in [
            ("font 16 px, lines 24 px", 16.0, 24.0),
            ("font back to 13 / 20", 13.0, 20.0),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                    if e.set_font(size, line) {
                        let f = t.frame(editor);
                        t.invalidate(f);
                    }
                }),
            ));
            steps.push((
                "  then scroll 1 px",
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll((ef.x + 300.0, ef.y + 200.0), 0.0, 1.0, true);
                }),
            ));
        }
        // Tab characters (D-150): drawn to tab stops; the caret steps over
        // one a stop at a time.
        let sx = syntax.clone();
        steps.push((
            "type a tab character",
            Box::new(move |t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::MOVE_TO_BEGINNING_OF_LINE);
                t.key_event(&Event::Ime(Ime::Commit("\t".into())));
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
            }),
        ));
        for name in ["caret left across the tab", "caret right across it"] {
            let left = name.contains("left");
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    let action = if left {
                        oxide_ui::kit::actions::MOVE_LEFT
                    } else {
                        oxide_ui::kit::actions::MOVE_RIGHT
                    };
                    t.perform_action(&action);
                }),
            ));
        }
        let sx = syntax.clone();
        steps.push((
            "type after the tab",
            Box::new(move |t: &mut WidgetTree| {
                t.key_event(&Event::Ime(Ime::Commit("y".into())));
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
            }),
        ));

        // The debugger (D-167): a breakpoint, a second (conditional), the
        // execution line arriving and stepping one row, values at line
        // ends, a line typed above (breakpoints move with it), then all
        // gone. Each repaints only its rows.
        fn caret_line(t: &mut WidgetTree, editor: WidgetId) -> usize {
            let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
            e.buffer.char_to_line_col(e.buffer.caret()).0.max(3)
        }
        fn bp(
            id: u64,
            line: usize,
            kind: oxide_editor::BreakpointKind,
        ) -> oxide_editor::BreakpointMark {
            oxide_editor::BreakpointMark { id, line, kind }
        }
        type DebugStep = fn(&mut EditorView, usize) -> Vec<oxide_render::Rect>;
        let debug_steps: [(&str, DebugStep); 11] = [
            ("a breakpoint", |e, l| {
                e.set_breakpoints(vec![bp(1, l - 2, oxide_editor::BreakpointKind::Line)])
            }),
            ("a conditional breakpoint", |e, l| {
                e.set_breakpoints(vec![
                    bp(1, l - 2, oxide_editor::BreakpointKind::Line),
                    bp(2, l, oxide_editor::BreakpointKind::Conditional),
                ])
            }),
            ("stopped: the execution line", |e, l| {
                e.set_execution_line(Some(l - 2))
            }),
            ("step over: one row down", |e, l| {
                e.set_execution_line(Some(l - 1))
            }),
            ("values at line ends", |e, l| {
                e.set_debug_values(vec![(l - 2, "x = 1".into()), (l - 1, "y = \"two\"".into())])
            }),
            ("a value changes", |e, l| {
                e.set_debug_values(vec![
                    (l - 2, "x = 10".into()),
                    (l - 1, "y = \"two\"".into()),
                ])
            }),
            // S22: one value marked changed, in its colour.
            ("a value marked changed", |e, l| {
                e.set_debug_value_parts(vec![oxide_editor::DebugValue {
                    line: l - 2,
                    parts: vec![
                        oxide_editor::ValuePart {
                            text: "x: 10".into(),
                            expr: "x".into(),
                            changed: true,
                        },
                        oxide_editor::ValuePart {
                            text: "y: 2".into(),
                            expr: "y".into(),
                            changed: false,
                        },
                    ],
                }])
            }),
            ("resumed: the line and values go", |e, _| {
                let mut r = e.set_execution_line(None);
                r.extend(e.set_debug_values(Vec::new()));
                r
            }),
            // An error's related places (S21): marked, labelled, joined.
            ("an error's related places", |e, l| {
                let at = |line: usize| e.buffer.rope().line_to_char(line);
                let (a, b) = (at(l - 2), at(l - 1));
                // Within the line, however short.
                let b_end = (b + 2).min(at(l).saturating_sub(1)).max(b);
                e.set_related(vec![
                    oxide_editor::RelatedMark {
                        range: a + 1..a + 3,
                        label: "borrowed here".into(),
                        primary: false,
                    },
                    oxide_editor::RelatedMark {
                        range: b..b_end,
                        label: String::new(),
                        primary: true,
                    },
                ])
            }),
            ("one related place left", |e, l| {
                let a = e.buffer.rope().line_to_char(l - 2);
                e.set_related(vec![oxide_editor::RelatedMark {
                    range: a + 1..a + 3,
                    label: "used later here".into(),
                    primary: true,
                }])
            }),
            ("the related places go", |e, _| e.set_related(Vec::new())),
        ];
        for (name, f) in debug_steps {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    let l = caret_line(t, editor);
                    let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                    let rects = f(e, l);
                    assert!(!rects.is_empty() && rects.len() <= 3, "{name}: {rects:?}");
                    for r in rects {
                        t.invalidate(r);
                    }
                }),
            ));
        }
        // A floating button at the top right (S22: Load Changes): shown,
        // kept in place while a typed line moves the text under it, gone.
        steps.push((
            "a floating button",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let rects = e.set_floating_button(Some(oxide_editor::FloatingButton {
                    icon: oxide_ui::icons::refresh().clone(),
                    tip: "Load Changes".into(),
                    action: oxide_ui::kit::Action::new("ide.loadBuildChanges"),
                }));
                assert_eq!(rects.len(), 1, "{rects:?}");
                for r in rects {
                    t.invalidate(r);
                }
            }),
        ));
        // Under it, the text scrolled the smallest step and back: blits
        // must repaint it where it is and where it was carried.
        for (name, dy) in [
            ("the text scrolled 1 px under the floating button", 1.0),
            ("and a row back", -21.0),
            ("and 20 px down again", 20.0),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll((ef.x + 200.0, ef.y + 200.0), 0.0, dy, true);
                }),
            ));
        }
        // Its glass: hovered, pressed, let go, each in place.
        for (name, k) in [
            ("the floating button hovered", 0),
            ("and pressed", 1),
            ("and let go", 2),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                    let r = e.floating_button_rect().expect("shown");
                    let p = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                    match k {
                        0 => t.mouse_moved(p),
                        1 => t.mouse_down(p, MouseButton::Left, 1),
                        _ => t.mouse_up(p, MouseButton::Left),
                    };
                }),
            ));
        }
        steps.push((
            "the floating button goes",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                for r in e.set_floating_button(None) {
                    t.invalidate(r);
                }
            }),
        ));
        let sx = syntax.clone();
        steps.push((
            "a line typed above the breakpoints (they move)",
            Box::new(move |t: &mut WidgetTree| {
                let l = caret_line(t, editor);
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let at = e.buffer.line_col_to_char(l - 3, 0);
                e.buffer.set_caret(at, false);
                t.key_event(&Event::Ime(Ime::Commit("\n".into())));
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let lines: Vec<usize> = e.breakpoints().iter().map(|m| m.line).collect();
                assert_eq!(lines, [l - 1, l + 1], "moved down a line");
            }),
        ));
        steps.push((
            "breakpoints removed",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                for r in e.set_breakpoints(Vec::new()) {
                    t.invalidate(r);
                }
            }),
        ));
        // The horizontal scrollbar (D-187): it shows once a line is wider
        // than the view, stays put while rows move under it, and goes
        // when the line does.
        let sx = syntax.clone();
        steps.push((
            "a long line: the horizontal bar shows",
            Box::new(move |t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::MOVE_TO_END_OF_LINE);
                t.key_event(&Event::Ime(Ime::Commit("w".repeat(400))));
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
            }),
        ));
        for (name, dx, dy) in [
            ("  scroll left 1 px", -1.0, 0.0),
            ("  scroll right 1 px", 1.0, 0.0),
            ("  scroll left 1 row of text", -40.0, 0.0),
            ("  scroll down 1 px", 0.0, 1.0),
            ("  scroll up 1 row", 0.0, -20.0),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    t.scroll((ef.x + 300.0, ef.y + 200.0), dx, dy, true);
                }),
            ));
        }
        steps.push((
            "  a press on the bar pages left",
            Box::new(move |t: &mut WidgetTree| {
                let at = (ef.x + 90.0, ef.y + ef.h - 5.0);
                t.mouse_down(at, MouseButton::Left, 1);
                t.mouse_up(at, MouseButton::Left);
            }),
        ));
        // It hides 2 s after it was last wanted (D-192), and comes back
        // when the mouse nears the bottom.
        steps.push((
            "  2 s later: the bar hides",
            Box::new(move |t: &mut WidgetTree| {
                std::thread::sleep(oxide_ui::kit::widgets::scrollbars::H_LINGER);
                std::thread::sleep(std::time::Duration::from_millis(100));
                // As a frame does: due timed repaints become damage.
                t.update(0.0);
            }),
        ));
        steps.push((
            "  the mouse near the bottom: it shows",
            Box::new(move |t: &mut WidgetTree| {
                t.mouse_moved((ef.x + 400.0, ef.y + ef.h - 6.0));
            }),
        ));
        let sx = syntax.clone();
        steps.push((
            "  a line typed above (rows move under the bar)",
            Box::new(move |t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::MOVE_TO_BEGINNING_OF_LINE);
                t.key_event(&Event::Ime(Ime::Commit("\n".into())));
                let doc = sx.borrow().clone().unwrap();
                reparse(t, editor, &doc);
            }),
        ));
        for name in ["  undo the line", "  undo the long line: the bar goes"] {
            let sx = syntax.clone();
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::UNDO);
                    let doc = sx.borrow().clone().unwrap();
                    reparse(t, editor, &doc);
                }),
            ));
        }

        // Multiple carets (D-211): each caret's rows repaint, from one
        // character up, and edits at several places.
        {
            use oxide_ui::kit::Action;
            use oxide_ui::kit::actions as a;
            let plain: [(&'static str, Action); 9] = [
                ("carets: clone below", a::CLONE_CARET_BELOW),
                ("carets: clone below again", a::CLONE_CARET_BELOW),
                ("carets: all right one char", a::MOVE_RIGHT),
                ("carets: all down a row", a::MOVE_DOWN),
                ("carets: all extend right", a::MOVE_RIGHT_SEL),
                ("carets: all collapse", a::MOVE_LEFT),
                ("carets: clone above", a::CLONE_CARET_ABOVE),
                ("carets: escape drops the others", a::CANCEL),
                ("carets: clone below once more", a::CLONE_CARET_BELOW),
            ];
            for (name, action) in plain {
                steps.push((
                    name,
                    Box::new(move |t: &mut WidgetTree| {
                        t.perform_action(&action);
                    }),
                ));
            }
            let edits: [(&'static str, Option<Action>, &'static str); 4] = [
                ("carets: type at each", None, "q"),
                ("carets: backspace at each", Some(a::DELETE_BACKWARD), ""),
                ("carets: a new line at each", Some(a::INSERT_NEWLINE), ""),
                ("carets: undo the new lines", Some(a::UNDO), ""),
            ];
            for (name, action, text) in edits {
                let sx = syntax.clone();
                steps.push((
                    name,
                    Box::new(move |t: &mut WidgetTree| {
                        match &action {
                            Some(action) => {
                                t.perform_action(action);
                            }
                            None => {
                                t.key_event(&Event::Ime(Ime::Commit(text.into())));
                            }
                        }
                        let doc = sx.borrow().clone().unwrap();
                        reparse(t, editor, &doc);
                    }),
                ));
            }
            let more: [(&'static str, Action); 8] = [
                ("carets: escape", a::CANCEL),
                ("occurrence: to the top", a::MOVE_TO_BEGINNING_OF_DOCUMENT),
                ("occurrence: down a row", a::MOVE_DOWN),
                ("occurrence: a word right", a::MOVE_WORD_RIGHT),
                ("occurrence: the word", a::ADD_NEXT_OCCURRENCE),
                ("occurrence: the next", a::ADD_NEXT_OCCURRENCE),
                ("occurrence: unselect it", a::UNSELECT_OCCURRENCE),
                ("occurrence: escape", a::CANCEL),
            ];
            for (name, action) in more {
                steps.push((
                    name,
                    Box::new(move |t: &mut WidgetTree| {
                        t.perform_action(&action);
                    }),
                ));
            }
        }

        // Column selection past short lines and Column Selection Mode
        // (D-213): virtual carets drawn at their column, typing pads.
        {
            use oxide_ui::kit::actions as a;
            for (name, actions) in [
                ("column mode: on", vec![a::COLUMN_MODE]),
                ("column mode: a row down", vec![a::MOVE_DOWN_SEL]),
                ("column mode: a column right", vec![a::MOVE_RIGHT_SEL]),
                (
                    "column mode: to a line end",
                    vec![a::MOVE_TO_END_OF_LINE_SEL],
                ),
                (
                    "column mode: two rows down",
                    vec![a::MOVE_DOWN_SEL, a::MOVE_DOWN_SEL],
                ),
                (
                    "column mode: escape, off",
                    vec![a::CANCEL, a::CANCEL, a::COLUMN_MODE],
                ),
            ] {
                steps.push((
                    name,
                    Box::new(move |t: &mut WidgetTree| {
                        for action in &actions {
                            t.perform_action(action);
                        }
                    }),
                ));
            }
        }

        // Soft wrap (D-217): on, the caret down and right through a wrapped
        // line's rows a row and a char at a time, typing that adds a row,
        // undo, off.
        {
            use oxide_ui::kit::actions as a;
            steps.push((
                "wrap: a long line",
                Box::new(move |t: &mut WidgetTree| {
                    t.perform_action(&a::MOVE_TO_BEGINNING_OF_DOCUMENT);
                    t.perform_action(&a::MOVE_TO_END_OF_LINE);
                    let long = " wrap".repeat(60);
                    t.key_event(&Event::Ime(Ime::Commit(long)));
                }),
            ));
            for (name, action) in [
                ("wrap: on", a::TOGGLE_SOFT_WRAP),
                ("wrap: to the top", a::MOVE_TO_BEGINNING_OF_DOCUMENT),
                ("wrap: down a row (same line)", a::MOVE_DOWN),
                ("wrap: right a char", a::MOVE_RIGHT),
                ("wrap: down again", a::MOVE_DOWN),
                ("wrap: up", a::MOVE_UP),
                ("wrap: to the line's end", a::MOVE_TO_END_OF_LINE),
            ] {
                steps.push((
                    name,
                    Box::new(move |t: &mut WidgetTree| {
                        t.perform_action(&action);
                    }),
                ));
            }
            steps.push((
                "wrap: typing adds a row",
                Box::new(move |t: &mut WidgetTree| {
                    t.key_event(&Event::Ime(Ime::Commit(" more".repeat(20))));
                }),
            ));
            for (name, action) in [
                ("wrap: undo it", a::UNDO),
                ("wrap: off", a::TOGGLE_SOFT_WRAP),
                ("wrap: undo the long line", a::UNDO),
            ] {
                steps.push((
                    name,
                    Box::new(move |t: &mut WidgetTree| {
                        t.perform_action(&action);
                    }),
                ));
            }
        }

        // Rendered doc comments (D-215): one rendered and moved past,
        // the book icons with the mouse over the gutter, all rendered and
        // shown as text again.
        {
            use oxide_ui::kit::actions as a;
            steps.push((
                "docs: down to a doc comment",
                Box::new(move |t: &mut WidgetTree| {
                    t.perform_action(&a::MOVE_TO_BEGINNING_OF_DOCUMENT);
                    for _ in 0..400 {
                        t.perform_action(&a::MOVE_DOWN);
                        let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                        let line = e.buffer.char_to_line_col(e.buffer.caret()).0;
                        if e.buffer.line(line).trim_start().starts_with("/// ") {
                            break;
                        }
                    }
                }),
            ));
            for (name, action) in [
                ("docs: render it", a::TOGGLE_RENDERED_DOC),
                ("docs: up over it", a::MOVE_UP),
                ("docs: back down to its item", a::MOVE_DOWN),
            ] {
                steps.push((
                    name,
                    Box::new(move |t: &mut WidgetTree| {
                        t.perform_action(&action);
                    }),
                ));
            }
            steps.push((
                "docs: mouse over the gutter",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_moved((ef.x + 30.0, line_y(3.0)));
                }),
            ));
            steps.push((
                "docs: mouse away",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_moved((ef.x + 300.0, line_y(3.0)));
                }),
            ));
            for (name, action) in [
                ("docs: as text again", a::TOGGLE_RENDERED_DOC),
                ("docs: render all", a::TOGGLE_ALL_RENDERED_DOCS),
                ("docs: all as text", a::TOGGLE_ALL_RENDERED_DOCS),
            ] {
                steps.push((
                    name,
                    Box::new(move |t: &mut WidgetTree| {
                        t.perform_action(&action);
                    }),
                ));
            }
        }

        // Folding (D-212): collapsing and expanding, moving over a fold, an
        // edit with folds, and fold markers showing as the mouse enters the
        // gutter and hiding as it leaves.
        {
            use oxide_ui::kit::Action;
            use oxide_ui::kit::actions as a;
            {
                let sx = syntax.clone();
                steps.push((
                    "fold: down into a block",
                    Box::new(move |t: &mut WidgetTree| {
                        for _ in 0..200 {
                            t.perform_action(&a::MOVE_DOWN);
                            let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                            let line = e.buffer.char_to_line_col(e.buffer.caret()).0;
                            let rope = e.buffer.rope().clone();
                            if let Some(doc) = sx.borrow().as_ref()
                                && !doc.borrow().scopes_at(&rope, line).is_empty()
                            {
                                break;
                            }
                        }
                    }),
                ));
            }
            let plain: [(&'static str, Vec<Action>); 6] = [
                ("fold: collapse it", vec![a::COLLAPSE_REGION]),
                ("fold: down over it", vec![a::MOVE_DOWN]),
                ("fold: back up", vec![a::MOVE_UP]),
                ("fold: expand it", vec![a::EXPAND_REGION]),
                ("fold: collapse all", vec![a::COLLAPSE_ALL_REGIONS]),
                ("fold: down a row", vec![a::MOVE_DOWN]),
            ];
            for (name, actions) in plain {
                steps.push((
                    name,
                    Box::new(move |t: &mut WidgetTree| {
                        for action in &actions {
                            t.perform_action(action);
                        }
                    }),
                ));
            }
            for (name, action) in [
                ("fold: type with folds", None),
                ("fold: undo it", Some(a::UNDO)),
            ] {
                let sx = syntax.clone();
                steps.push((
                    name,
                    Box::new(move |t: &mut WidgetTree| {
                        match &action {
                            Some(action) => {
                                t.perform_action(action);
                            }
                            None => {
                                t.key_event(&Event::Ime(Ime::Commit("z".into())));
                            }
                        }
                        let doc = sx.borrow().clone().unwrap();
                        reparse(t, editor, &doc);
                    }),
                ));
            }
            steps.push((
                "fold: mouse over the gutter",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_moved((ef.x + 30.0, line_y(4.0)));
                }),
            ));
            steps.push((
                "fold: mouse back to the text",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_moved((ef.x + 300.0, line_y(4.0)));
                }),
            ));
            steps.push((
                "fold: expand all",
                Box::new(move |t: &mut WidgetTree| {
                    t.perform_action(&a::EXPAND_ALL_REGIONS);
                }),
            ));
            steps.push((
                "fold: mouse over the gutter, open",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_moved((ef.x + 30.0, line_y(6.0)));
                }),
            ));
            // The hover's fades (D-242): a number's dot and the fold
            // markers, painted a frame at a time.
            for _ in 0..4 {
                steps.push((
                    "gutter: a frame of the hover's fades",
                    Box::new(move |t: &mut WidgetTree| {
                        t.update(0.04);
                    }),
                ));
            }
            steps.push((
                "fold: and away",
                Box::new(move |t: &mut WidgetTree| {
                    t.mouse_moved((ef.x + 300.0, line_y(6.0)));
                }),
            ));
            for _ in 0..4 {
                steps.push((
                    "gutter: a frame of the fades going",
                    Box::new(move |t: &mut WidgetTree| {
                        t.update(0.04);
                    }),
                ));
            }
        }

        // The Project tree under its blurred header and foot (D-223): the
        // smallest scrolls and a selection moving past the foot.
        steps.push((
            "project: expand all",
            Box::new(move |t: &mut WidgetTree| {
                t.set_focus(Some(project));
                t.perform_action(&oxide_ui::kit::actions::EXPAND_ALL);
            }),
        ));
        for (name, dy) in [
            ("project: 1 px under the header", 1.0),
            ("project: 7 px under the header", 7.0),
            ("project: 3 px back up", -3.0),
            ("project: 5.3 rows", 5.3 * oxide_ui::tree::ROW_HEIGHT),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    let pf = t.frame(project);
                    t.scroll((pf.x + 100.0, pf.y + 200.0), 0.0, dy, true);
                }),
            ));
        }
        steps.push((
            "project: click a row near the foot",
            Box::new(move |t: &mut WidgetTree| {
                let pf = t.frame(project);
                let at = (pf.x + 100.0, pf.y + pf.h - 50.0);
                t.mouse_down(at, MouseButton::Left, 1);
                t.mouse_up(at, MouseButton::Left);
            }),
        ));
        for name in ["project: Down", "project: Down past the foot"] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    t.perform_action(&oxide_ui::kit::actions::MOVE_DOWN);
                }),
            ));
        }
        // The foot fades with the scroll left over its last 28 px (D-226):
        // step through them a few px at a time, to the end and back.
        steps.push((
            "project: to the end",
            Box::new(move |t: &mut WidgetTree| {
                let pf = t.frame(project);
                t.scroll((pf.x + 100.0, pf.y + 200.0), 0.0, 1.0e6, true);
            }),
        ));
        for (name, dy) in [
            ("project: 3 px back (the foot faint)", -3.0),
            ("project: 11 px back", -11.0),
            ("project: 20 px back (the foot full)", -20.0),
            ("project: 6 px on", 6.0),
            ("project: 1 px on", 1.0),
            ("project: to the end again", 100.0),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    let pf = t.frame(project);
                    t.scroll((pf.x + 100.0, pf.y + 200.0), 0.0, dy, true);
                }),
            ));
        }
        steps.push((
            "project: 1 px back up",
            Box::new(move |t: &mut WidgetTree| {
                let pf = t.frame(project);
                t.scroll((pf.x + 100.0, pf.y + 200.0), 0.0, -1.0, true);
            }),
        ));
        // A wheel's momentum, painted frame by frame as the app does, near
        // the end so the foot fades out and in while the rows move (D-225,
        // D-226).
        steps.push((
            "project: 40 px from the end",
            Box::new(move |t: &mut WidgetTree| {
                let pf = t.frame(project);
                t.scroll((pf.x + 100.0, pf.y + 200.0), 0.0, -40.0, true);
                while t.update(1.0 / 120.0) {}
            }),
        ));
        for (dir, notch) in [("down", 40.0f32), ("up", -60.0)] {
            steps.push((
                if dir == "down" {
                    "project: wheel down a notch"
                } else {
                    "project: wheel up a notch"
                },
                Box::new(move |t: &mut WidgetTree| {
                    let pf = t.frame(project);
                    t.scroll((pf.x + 100.0, pf.y + 200.0), 0.0, notch, false);
                }),
            ));
            for i in 0..30 {
                steps.push((
                    if i % 10 == 0 {
                        "project: a frame of momentum"
                    } else {
                        "project: …"
                    },
                    Box::new(move |t: &mut WidgetTree| {
                        t.update(1.0 / 120.0);
                    }),
                ));
            }
        }
        // Sideways (D-227): a narrower column leaves rows wider than the
        // view; the x bar shows, and its row stays out of vertical blits.
        let scroll_project = move |t: &mut WidgetTree, dx: f32, dy: f32| {
            let pf = t.frame(project);
            // Each step a gesture of its own: one sideways would drop the
            // next one's vertical move (D-364).
            t.new_scroll_gesture();
            t.scroll((pf.x + 60.0, pf.y + 200.0), dx, dy, true);
        };
        steps.push((
            "project: narrower (the x bar shows)",
            Box::new(move |t: &mut WidgetTree| {
                oxide_ui::kit::widgets::set_pane_size(t, split, 150.0);
            }),
        ));
        for (name, dx, dy) in [
            ("project: 7 px sideways", 7.0, 0.0),
            ("project: 1 px sideways", 1.0, 0.0),
            ("project: 3 px back sideways", -3.0, 0.0),
            ("project: 1 px down with the x bar", 0.0, 1.0),
            ("project: 24 px up with the x bar", 0.0, -24.0),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| scroll_project(t, dx, dy)),
            ));
        }
        // The setting off (D-227): an opaque header, a hairline under it
        // once scrolled; across y = 0 both ways, a pixel at a time.
        steps.push((
            "project: opaque header with a hairline",
            Box::new(move |t: &mut WidgetTree| {
                let panel = t.parent(project).unwrap();
                let header = t.children(panel)[1];
                if let Some(p) = t.get_mut_quiet::<oxide_ui::kit::widgets::Panel>(header) {
                    p.backdrop = None;
                    p.background = Some(oxide_ui::theme::PANEL.into());
                    p.layer = true;
                }
                let v = t
                    .get_mut_quiet::<oxide_ui::tree::TreeView>(project)
                    .unwrap();
                v.clear_foot();
                v.set_top_hairline(true);
                let f = t.frame(panel);
                t.invalidate(f);
            }),
        ));
        for (name, dy) in [
            ("project: hairline: 1 px", 1.0),
            ("project: hairline: 7 px", 7.0),
            ("project: hairline: 3 px back", -3.0),
            ("project: hairline: to the top (it goes)", -1.0e6),
            ("project: hairline: 1 px down (it comes)", 1.0),
            (
                "project: hairline: 5.3 rows",
                5.3 * oxide_ui::tree::ROW_HEIGHT,
            ),
            ("project: hairline: 1 px back to the top", -1.0e6),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| scroll_project(t, 0.0, dy)),
            ));
        }
        // A hairline with nothing over the inset (the Agent Sessions list's
        // own 3 px): rows passing through it repaint there too.
        steps.push((
            "project: hairline, the inset uncovered",
            Box::new(move |t: &mut WidgetTree| {
                let panel = t.parent(project).unwrap();
                let header = t.children(panel)[1];
                if let Some(p) = t.get_mut_quiet::<oxide_ui::kit::widgets::Panel>(header) {
                    p.background = None;
                    p.layer = false;
                }
                let f = t.frame(panel);
                t.invalidate(f);
            }),
        ));
        for (name, dy) in [
            ("project: uncovered: 1 px", 1.0),
            ("project: uncovered: 7 px", 7.0),
            ("project: uncovered: 3 px back", -3.0),
            (
                "project: uncovered: 2 rows",
                2.0 * oxide_ui::tree::ROW_HEIGHT,
            ),
            ("project: uncovered: 1 px back", -1.0),
            ("project: uncovered: to the top", -1.0e6),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| scroll_project(t, 0.0, dy)),
            ));
        }
        steps.push((
            "project: header opaque again",
            Box::new(move |t: &mut WidgetTree| {
                let panel = t.parent(project).unwrap();
                let header = t.children(panel)[1];
                if let Some(p) = t.get_mut_quiet::<oxide_ui::kit::widgets::Panel>(header) {
                    p.background = Some(oxide_ui::theme::PANEL.into());
                    p.layer = true;
                }
                let f = t.frame(panel);
                t.invalidate(f);
            }),
        ));
        // Indent guides (D-229): on, then scrolled a pixel and sideways.
        steps.push((
            "project: indent guides on",
            Box::new(move |t: &mut WidgetTree| {
                let v = t
                    .get_mut_quiet::<oxide_ui::tree::TreeView>(project)
                    .unwrap();
                v.set_indent_guides(true);
                let f = t.frame(project);
                t.invalidate(f);
            }),
        ));
        for (name, dx, dy) in [
            ("project: guides: 1 px down", 0.0, 1.0),
            ("project: guides: 5 px sideways", 5.0, 0.0),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| scroll_project(t, dx, dy)),
            ));
        }
        steps.push((
            "project: Up to the header",
            Box::new(move |t: &mut WidgetTree| {
                let v = t
                    .get_mut_quiet::<oxide_ui::tree::TreeView>(project)
                    .unwrap();
                let first = (v.scroll / oxide_ui::tree::ROW_HEIGHT) as usize;
                v.select(first + 1);
                let f = t.frame(project);
                t.invalidate(f);
                t.perform_action(&oxide_ui::kit::actions::MOVE_UP);
                t.perform_action(&oxide_ui::kit::actions::MOVE_UP);
            }),
        ));

        // Tables (D-1092): a Markdown table inserted, then shown lined up
        // with markers; a cell typed wider and narrower (the other rows
        // pad again), a marker hovered, its delimiter deleted (it goes,
        // the markers' row with it).
        let table_at: Rc<std::cell::Cell<usize>> = Default::default();
        let ta = table_at.clone();
        steps.push((
            "table: inserted",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let line = e.buffer.char_to_line_col(e.buffer.caret()).0;
                let at = e.buffer.line_col_to_char(line, 0);
                ta.set(at);
                let table = "| a | bb |\n|---|---|\n| ccc | d |\n".to_string();
                let mut rects = e.apply_edits_keeping_caret(vec![(at..at, table)]);
                // The caret into cell `a`, the editor focused, for typing.
                rects.extend(e.set_selections(&[oxide_text::Selection::caret(at + 3)]));
                for r in rects {
                    t.invalidate(r);
                }
                t.set_focus(Some(editor));
            }),
        ));
        steps.push((
            "table: shown lined up, with markers",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let finder: oxide_editor::TableFinder =
                    std::sync::Arc::new(oxide_lang_markdown::find_tables);
                let on = oxide_editor::TableOptions {
                    align: true,
                    markers: true,
                };
                if e.set_tables(Some(finder), on) {
                    let f = t.frame(editor);
                    t.invalidate(f);
                }
            }),
        ));
        let ta = table_at.clone();
        steps.push((
            "table: a cell typed wider",
            Box::new(move |t: &mut WidgetTree| {
                let _ = ta.get();
                t.key_event(&Event::Ime(Ime::Commit("x".into())));
                t.key_event(&Event::Ime(Ime::Commit("y".into())));
            }),
        ));
        steps.push((
            "table: narrower again",
            Box::new(|t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::DELETE_BACKWARD);
            }),
        ));
        // Soft wrap leaves it whole (D-1096): a cell typed past the
        // view's edge scrolls sideways, and back.
        steps.push((
            "table: wrap on (it stays whole)",
            Box::new(|t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::TOGGLE_SOFT_WRAP);
            }),
        ));
        steps.push((
            "table: a cell typed past the edge",
            Box::new(|t: &mut WidgetTree| {
                t.key_event(&Event::Ime(Ime::Commit("w".repeat(160))));
            }),
        ));
        steps.push((
            "table: a char narrower, scrolled",
            Box::new(|t: &mut WidgetTree| {
                t.perform_action(&oxide_ui::kit::actions::DELETE_BACKWARD);
            }),
        ));
        for (name, action) in [
            (
                "table: to the row's start",
                oxide_ui::kit::actions::MOVE_TO_BEGINNING_OF_LINE,
            ),
            (
                "table: the narrower char undone",
                oxide_ui::kit::actions::UNDO,
            ),
            ("table: the wide cell undone", oxide_ui::kit::actions::UNDO),
            ("table: wrap off", oxide_ui::kit::actions::TOGGLE_SOFT_WRAP),
        ] {
            steps.push((
                name,
                Box::new(move |t: &mut WidgetTree| {
                    t.perform_action(&action);
                }),
            ));
        }
        let ta = table_at.clone();
        steps.push((
            "table: a column's marker hovered",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let r = e.char_rect(ta.get() + 2);
                t.mouse_moved((r.x + r.w, r.y - r.h / 2.0));
            }),
        ));
        let ta = table_at.clone();
        steps.push((
            "table: its delimiter deleted (it goes)",
            Box::new(move |t: &mut WidgetTree| {
                let e = t.get_mut_quiet::<EditorView>(editor).unwrap();
                let line = e.buffer.char_to_line_col(ta.get()).0 + 1;
                let a = e.buffer.line_col_to_char(line, 0);
                let b = e.buffer.line_col_to_char(line + 1, 0);
                for r in e.apply_edits_keeping_caret(vec![(a..b, String::new())]) {
                    t.invalidate(r);
                }
            }),
        ));

        let mut ok = true;
        println!("== editor-spike partial-redraw verification ==");
        for (step_no, (name, step)) in steps.into_iter().enumerate() {
            step(&mut tree);
            tree.layout(logical, scale, &mut text);
            scene.clear(scale);
            let damage = tree.paint(&mut scene, &mut text);
            let blits = tree.take_blits();
            if std::env::var_os("OXIDE_VERIFY_DAMAGE").is_some() {
                println!("    damage {damage:?}; blits {blits:?}");
            }
            if damage.is_some() {
                for b in &blits {
                    let r = b.rect;
                    let (x0, y0) = ((r.x * scale).round() as u32, (r.y * scale).round() as u32);
                    let (x1, y1) = (
                        ((r.x + r.w) * scale).round() as u32,
                        ((r.y + r.h) * scale).round() as u32,
                    );
                    renderer.blit(
                        &gpu,
                        &incremental,
                        &scratch,
                        [x0, y0, x1 - x0, y1 - y0],
                        (b.dx * scale).round() as i32,
                        (b.dy * scale).round() as i32,
                    );
                }
            }
            let scissors: Option<Vec<[u32; 4]>> = damage.as_ref().map(|rects| {
                rects
                    .iter()
                    .map(|r| {
                        let (x0, y0) = ((r.x * scale).floor() as u32, (r.y * scale).floor() as u32);
                        let (x1, y1) = (
                            ((r.x + r.w) * scale).ceil() as u32,
                            ((r.y + r.h) * scale).ceil() as u32,
                        );
                        [x0, y0, x1 - x0, y1 - y0]
                    })
                    .collect()
            });
            renderer.render_region(
                &gpu,
                &scene,
                &mut text,
                &inc_view,
                Some(&incremental),
                px,
                damage.is_none().then_some(theme::BG.get()),
                scissors.as_deref(),
            );

            if let Ok(dir) = std::env::var("OXIDE_VERIFY_PNG_DIR") {
                // Debug: save each step's incremental frame.
                let rgba = renderer.read_texture(&gpu, &incremental);
                let path = format!("{dir}/editor-{step_no:02}.png");
                let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
                let mut enc = png::Encoder::new(file, px.0, px.1);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                enc.write_header().unwrap().write_image_data(&rgba).unwrap();
            }
            tree.invalidate_all();
            scene.clear(scale);
            tree.paint(&mut scene, &mut text);
            renderer.render_region(
                &gpu,
                &scene,
                &mut text,
                &ref_view,
                Some(&reference),
                px,
                Some(theme::BG.get()),
                None,
            );

            let a = renderer.read_texture(&gpu, &incremental);
            let b = renderer.read_texture(&gpu, &reference);
            if let Ok(dir) = std::env::var("OXIDE_VERIFY_PNG_DIR") {
                // Debug: the reference (full redraw) too.
                let path = format!("{dir}/editor-{step_no:02}-ref.png");
                let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
                let mut enc = png::Encoder::new(file, px.0, px.1);
                enc.set_color(png::ColorType::Rgba);
                enc.set_depth(png::BitDepth::Eight);
                enc.write_header().unwrap().write_image_data(&b).unwrap();
            }
            let mut differing = 0;
            let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
            for (i, (p, q)) in a
                .as_chunks::<4>()
                .0
                .iter()
                .zip(b.as_chunks::<4>().0)
                .enumerate()
            {
                if p.iter().zip(q.iter()).any(|(x, y)| x.abs_diff(*y) > 1) {
                    differing += 1;
                    let (x, y) = (i as u32 % px.0, i as u32 / px.0);
                    (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
                }
            }
            if differing > 0 {
                println!(
                    "    differing pixels within logical ({:.0},{:.0})–({:.0},{:.0}); damage: {:?}",
                    x0 as f32 / scale,
                    y0 as f32 / scale,
                    x1 as f32 / scale,
                    y1 as f32 / scale,
                    damage
                );
            }
            let area = match &damage {
                None => 100.0,
                Some(rects) => {
                    rects.iter().map(|r: &Rect| r.w * r.h).sum::<f32>() / (logical.0 * logical.1)
                        * 100.0
                }
            };
            println!(
                "{name:<28} repainted {:>5.1}% in {} rect(s){} · {} differing pixels",
                area,
                damage.as_ref().map_or(1, |d| d.len()),
                if blits.is_empty() {
                    String::new()
                } else {
                    format!(" + {} blit(s)", blits.len())
                },
                differing
            );
            ok &= differing == 0;
        }
        let n = with_headers.get();
        println!("sticky headers showed in {n} of 7 sticky steps");
        ok &= n >= 5;
        ok
    }
}

/// `--bench-drag`: headless timing of mouse-drag selection through the
/// tree (press, 300 drags along and across lines, release), each followed
/// by layout and scene painting, as `KitWindow` does per event.
fn drag_bench(mut tree: WidgetTree, editor: WidgetId) {
    use oxide_render::{Scene, TextSystem};
    use winit::event::MouseButton;
    let mut text = TextSystem::new();
    let mut scene = Scene::new(2.0);
    let size = (1280.0, 860.0);
    tree.layout(size, 2.0, &mut text);
    tree.paint(&mut scene, &mut text);
    let f = tree.frame(editor);
    let (x0, y0) = (f.x + 80.0, f.y + 200.0);
    tree.mouse_down((x0, y0), MouseButton::Left, 1);
    let mut event_ms = Vec::new();
    let mut frame_ms = Vec::new();
    let mut damage_area = Vec::new();
    for i in 0..300 {
        let t = Instant::now();
        // Mostly horizontal, drifting down a line every 50 events.
        let pos = (
            x0 + (i % 100) as f32 * 6.0,
            y0 + (i / 50) as f32 * oxide_editor::LINE_HEIGHT,
        );
        tree.mouse_moved(pos);
        oxide_ui::kit::view::flush(&mut tree);
        event_ms.push(t.elapsed().as_secs_f32() * 1000.0);
        let t = Instant::now();
        tree.layout(size, 2.0, &mut text);
        scene.clear(2.0);
        let damage = tree.paint(&mut scene, &mut text);
        frame_ms.push(t.elapsed().as_secs_f32() * 1000.0);
        let area: f32 = damage.map_or(size.0 * size.1, |d| d.iter().map(|r| r.w * r.h).sum());
        damage_area.push(area / (size.0 * size.1) * 100.0);
    }
    tree.mouse_up((x0, y0), MouseButton::Left);
    let (e, f, a) = (
        oxide_ui::stats::Summary::of(&event_ms),
        oxide_ui::stats::Summary::of(&frame_ms),
        oxide_ui::stats::Summary::of(&damage_area),
    );
    println!("== editor-spike drag bench (300 drag events, headless) ==");
    println!(
        "event handling: mean {:.3} p99 {:.3} max {:.3} ms",
        e.mean, e.p99, e.max
    );
    println!(
        "layout + paint: mean {:.3} p99 {:.3} max {:.3} ms",
        f.mean, f.p99, f.max
    );
    println!(
        "repainted area: mean {:.1}% p99 {:.1}% max {:.1}%",
        a.mean, a.p99, a.max
    );
}
