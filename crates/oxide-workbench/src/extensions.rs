//! Inspections and actions contributed as code (ADR 0018, D-380): a
//! plugin's, run on worker threads. The workbench doesn't know where they
//! come from: a plugin's WASM component, or built-in Rust.
//!
//! - An **inspection** looks at a file's text and returns problems; they
//!   show as squiggles and in the Problems view, with a language server's.
//!   The active file is inspected when it opens and after edits pause.
//! - An **action** (IntelliJ's `AnAction`) is shown in its places (the
//!   main menu, the editor's and the Project view's context menus,
//!   Generate, the main toolbar). An `update` step, run off the UI thread
//!   whenever what it's for changes, decides whether it's enabled, shown
//!   and what it's called; `run` gets the editor's file and carets or the
//!   Project view's selection, and returns edits to those files, new
//!   files, the carets afterwards and a message (D-1797089937).
//! - An **annotator** looks at a file's text and the leaves of its syntax
//!   tree it asks for (brackets, say), and returns styled ranges: syntax
//!   color keys drawn over the grammar's and the server's colors
//!   (D-1797046249, IntelliJ's `Annotator`). Every open file is
//!   annotated when it opens, after each parse, and when the theme
//!   changes.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxide_ui::kit::Action;

use crate::syntax_theme::Highlight;

/// Where an action is shown or run from (IntelliJ's action places).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionPlace {
    /// The main menu, a key, or Find Action.
    MainMenu,
    /// The editor's context menu.
    EditorPopup,
    /// The Project view's context menu.
    ProjectViewPopup,
    /// Code ▸ Generate… (⌘N).
    Generate,
    /// The main toolbar.
    MainToolbar,
}

/// A caret: where it is, and its selection (empty without one); bytes.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Caret {
    pub offset: usize,
    pub selection: Range<usize>,
}

/// A file an action is given: its path, and its text if it's a text file
/// (none for a folder, or a file too big or not text).
#[derive(Clone, Debug, PartialEq)]
pub struct GivenFile {
    pub path: PathBuf,
    pub text: Option<String>,
}

/// What an action is updated or run for (IntelliJ's `AnActionEvent`).
#[derive(Clone, Debug, PartialEq)]
pub struct ActionEvent {
    pub place: ActionPlace,
    /// The project's folder.
    pub root: PathBuf,
    /// The editor's file, if there's an editor.
    pub file: Option<GivenFile>,
    /// Its language (the grammar's name; empty without one).
    pub language: String,
    /// Its carets, the primary first.
    pub carets: Vec<Caret>,
    /// The Project view's selection, in [`ActionPlace::ProjectViewPopup`].
    pub selected: Vec<GivenFile>,
}

/// Whether an action is enabled and shown, and its title for now
/// (IntelliJ's `Presentation`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Presentation {
    pub enabled: bool,
    pub visible: bool,
    pub title: Option<String>,
}

impl Default for Presentation {
    fn default() -> Self {
        Self {
            enabled: true,
            visible: true,
            title: None,
        }
    }
}

/// Edits to a file: its path, and byte ranges in the text it was given
/// with their new text.
pub type FileEdits = (PathBuf, Vec<(Range<usize>, String)>);

/// What it did: edits to the files it was given (bytes, in the text
/// given), new files, the editor's carets afterwards (in its new text),
/// and a message.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionOutcome {
    pub edits: Vec<FileEdits>,
    pub created: Vec<(PathBuf, String)>,
    pub carets: Option<Vec<Caret>>,
    pub message: Option<String>,
}

pub type ActionFn = Arc<dyn Fn(&ActionEvent) -> Result<ActionOutcome, String> + Send + Sync>;
pub type UpdateFn = Arc<dyn Fn(&ActionEvent) -> Result<Presentation, String> + Send + Sync>;

/// Which menu of the main menu shows an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuPlace {
    Code,
    Edit,
    Tools,
    None,
}

pub struct ActionContribution {
    pub action: Action,
    pub title: String,
    /// As the keymap writes them (`cmd+alt+s`).
    pub keys: Option<String>,
    pub menu: MenuPlace,
    /// Where else it shows: the context menus, Generate, the toolbar.
    pub places: Vec<ActionPlace>,
    /// Its icon (an SVG), for the toolbar and menus.
    pub icon: Option<oxide_render::Icon>,
    /// The files it applies to (all, if empty).
    pub extensions: Vec<String>,
    /// Decides whether it's enabled and shown (none: enabled wherever
    /// it applies).
    pub update: Option<UpdateFn>,
    pub run: ActionFn,
}

/// The largest file an action is given the text of (IntelliJ's own
/// limit for loading a file's text, 2.5 MB, rounded).
pub const MAX_GIVEN_FILE: u64 = 2 * 1024 * 1024;

/// What an action's event is made from on the UI thread: cheap to make
/// (a rope is shared), turned into an [`ActionEvent`] on a worker.
#[derive(Clone)]
pub struct EventSource {
    pub place: ActionPlace,
    pub root: PathBuf,
    /// The editor's file and text.
    pub file: Option<(PathBuf, oxide_syntax::Rope)>,
    pub language: String,
    pub carets: Vec<Caret>,
    /// The Project view's selection, with the text of those open in an
    /// editor (the others are read from the disk).
    pub selected: Vec<(PathBuf, Option<oxide_syntax::Rope>)>,
    /// The selected files not open: each one's modification time and
    /// length when the source was made (a popup opening), so a file
    /// changed on disk since asks its updates again.
    pub stamps: Vec<(u64, u64)>,
}

impl EventSource {
    /// The event, reading the selected files that aren't open (off the
    /// UI thread).
    pub fn event(&self) -> ActionEvent {
        let read = |p: &Path| {
            let m = std::fs::metadata(p).ok()?;
            if !m.is_file() || m.len() > MAX_GIVEN_FILE {
                return None;
            }
            oxide_text::read_text(p).ok().map(|(t, _)| t)
        };
        ActionEvent {
            place: self.place,
            root: self.root.clone(),
            file: self.file.as_ref().map(|(p, r)| GivenFile {
                path: p.clone(),
                text: Some(r.to_string()),
            }),
            language: self.language.clone(),
            carets: self.carets.clone(),
            selected: self
                .selected
                .iter()
                .map(|(p, r)| GivenFile {
                    path: p.clone(),
                    text: match r {
                        Some(r) => Some(r.to_string()),
                        None => read(p),
                    },
                })
                .collect(),
        }
    }

    /// What its update depends on, whatever the place: the files, the
    /// open ones' text versions (from the caller) and the carets.
    pub fn key(&self, versions: &[(PathBuf, u64)]) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        self.file.as_ref().map(|(p, _)| p).hash(&mut h);
        self.language.hash(&mut h);
        self.carets.hash(&mut h);
        for (p, _) in &self.selected {
            p.hash(&mut h);
        }
        self.stamps.hash(&mut h);
        versions.hash(&mut h);
        h.finish()
    }
}

/// What an annotator looks at.
#[derive(Clone, Debug, PartialEq)]
pub struct AnnotateInput {
    pub path: PathBuf,
    /// The grammar's name; empty without one.
    pub language: String,
    pub text: String,
    /// The syntax tree's leaves of the kinds it asked for, in order:
    /// (bytes, kind).
    pub tokens: Vec<(Range<usize>, String)>,
}

/// A styled range: `bytes` in the text drawn in `style`, a syntax color
/// key (`keyword`, or a plugin's own), falling back by prefix.
#[derive(Clone, Debug, PartialEq)]
pub struct Annotation {
    pub bytes: Range<usize>,
    pub style: String,
}

pub type AnnotateFn = Arc<dyn Fn(&AnnotateInput) -> Result<Vec<Annotation>, String> + Send + Sync>;

pub struct AnnotatorContribution {
    /// Shown in errors.
    pub name: String,
    /// The files it looks at (all, if empty).
    pub extensions: Vec<String>,
    /// The leaf kinds it's given (`(`, `{`); none: the text alone.
    pub tokens: Vec<String>,
    pub annotate: AnnotateFn,
}

impl AnnotatorContribution {
    pub fn applies_to(&self, path: &Path) -> bool {
        applies(&self.extensions, path)
    }
}

/// Everything contributed as code.
#[derive(Default)]
pub struct Extensions {
    /// Plugins' inspections, as the platform's (D-710): in Settings ▸
    /// Editor ▸ Inspections, suppressible, run by the local runner on
    /// every open file and by Inspect Code.
    pub inspections: Vec<crate::inspections::InspectionContribution>,
    pub actions: Vec<ActionContribution>,
    pub annotators: Vec<AnnotatorContribution>,
}

fn applies(extensions: &[String], path: &Path) -> bool {
    extensions.is_empty()
        || path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| extensions.iter().any(|x| x == e))
}

impl ActionContribution {
    pub fn applies_to(&self, path: &Path) -> bool {
        applies(&self.extensions, path)
    }
}

/// A finished action: the event it ran for, the text versions of the
/// open files it was given (edits to a file changed since are refused),
/// and what came back (none: its update had it disabled or hidden).
pub struct Acted {
    pub title: String,
    pub event: ActionEvent,
    pub versions: Vec<(PathBuf, u64)>,
    pub outcome: Option<Result<ActionOutcome, String>>,
}

/// Updates to run for one event: each action's update at a place, and
/// the key the results are for.
pub struct UpdateJob {
    pub key: u64,
    pub source: EventSource,
    pub actions: Vec<(Action, ActionPlace, UpdateFn)>,
    pub wake: Box<dyn Fn() + Send>,
}

impl UpdateJob {
    /// Whether it updates every (action, place) `other` does, so running
    /// it makes `other` needless.
    fn covers(&self, other: &UpdateJob) -> bool {
        other
            .actions
            .iter()
            .all(|(a, p, _)| self.actions.iter().any(|(b, q, _)| a == b && p == q))
    }
}

/// A finished update: (action, place, key, presentation).
pub type Updated = (Action, ActionPlace, u64, Presentation);

/// Annotators' styles for a file: what they were made for, and the styled
/// rows.
pub type Annotated = (AnnotatedFor, crate::semantic::Rows);

/// What an annotation run was for: the editor, its file's path (a rename
/// keeps the editor and the text), its text version and the theme's
/// generation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AnnotatedFor {
    pub editor: oxide_ui::kit::WidgetId,
    pub path: PathBuf,
    pub version: u64,
    pub generation: u64,
}

/// At most this many annotations from one run are drawn, and at most this
/// many row pieces made from them (a range over many lines makes one per
/// line): an annotator returning more is cut off there, with a message,
/// so its result can't hold the one annotation run for long or take much
/// memory. Rainbow Brackets on a 10,000-line file returns about 110,000
/// (D-1797046249).
pub const MAX_ANNOTATIONS: usize = 1_000_000;
pub const MAX_ANNOTATION_PIECES: usize = 2_000_000;

/// A style key longer than this is dropped, and a run looks up at most
/// this many keys and prefixes (`a.b.c` is up to three; each distinct key
/// once): an annotator's keys can't make the host hash gigabytes. Real
/// ones use a handful (Rainbow Brackets six).
pub const MAX_STYLE_KEY: usize = 128;
pub const MAX_STYLE_LOOKUPS: usize = 10_000;

/// What an annotation run needs from the UI thread: the editor, its path,
/// text version and text, and its syntax tree for that version (if it has
/// a grammar) with the grammar's name.
pub struct AnnotateJob {
    pub editor: oxide_ui::kit::WidgetId,
    pub path: PathBuf,
    pub version: u64,
    pub rope: oxide_syntax::Rope,
    pub tree: Option<(oxide_syntax::tree_sitter::Tree, &'static str)>,
}

/// Runs actions and annotators off the UI thread; results come back
/// through shared slots and a wake.
#[derive(Default)]
pub struct Runner {
    /// A finished action: (path, version, outcome).
    pub acted: Arc<Mutex<Vec<Acted>>>,
    /// Finished updates.
    pub updated: Arc<Mutex<Vec<Updated>>>,
    /// The updates' thread, started on first use: it takes the latest
    /// job, dropping any it hasn't started.
    updater: Option<std::sync::mpsc::Sender<UpdateJob>>,
    /// Per editor, the (text version, theme generation) last annotated.
    annotated_for: std::collections::HashMap<oxide_ui::kit::WidgetId, AnnotatedFor>,
    annotating: Arc<Mutex<bool>>,
    /// Finished annotations.
    pub annotated: Arc<Mutex<Vec<Annotated>>>,
    /// The run whose thread couldn't start, how many times, and when to
    /// try again: each run (editor, name, version, theme) gets its own
    /// tries.
    annotate_failed: Option<(AnnotatedFor, u32)>,
    annotate_retry: Option<Instant>,
}

/// What [`Runner::annotate`] did.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum AnnotateStart {
    /// A run started; its wake starts the next.
    Started,
    /// One is running; its wake starts the next.
    Busy,
    /// The thread couldn't start: try again then (a timed redraw).
    RetryAt(Instant),
    /// The thread couldn't start for the last time: this run is given up
    /// (until the next edit or theme) and no worker will wake, so the
    /// caller goes on to the next editor.
    GaveUp,
}

/// Tries at starting an annotators' thread for one version before giving
/// it up (the next edit or theme tries again), each waiting
/// [`ANNOTATE_RETRY`] times its number longer.
const ANNOTATE_TRIES: u32 = 3;
const ANNOTATE_RETRY: Duration = Duration::from_millis(250);

impl Runner {
    /// Whether `editor` needs annotating at `version` in the current
    /// theme: annotators apply to its file, it hasn't been done, and no
    /// run is going (the next starts when that one wakes). Asked before
    /// [`Runner::annotate`], so a job is only made when needed.
    pub fn wants_annotations(
        &self,
        ext: &Extensions,
        editor: oxide_ui::kit::WidgetId,
        path: &Path,
        version: u64,
    ) -> bool {
        let now = AnnotatedFor {
            editor,
            path: path.to_path_buf(),
            version,
            generation: oxide_ui::theme::generation(),
        };
        self.annotated_for.get(&editor) != Some(&now)
            && ext.annotators.iter().any(|a| a.applies_to(path))
            && !*self.annotating.lock().unwrap_or_else(|e| e.into_inner())
            && self.annotate_retry.is_none_or(|t| Instant::now() >= t)
    }

    /// `editor`'s file has no annotator now (renamed to one none applies
    /// to): forget it, and say whether it had been annotated, so its
    /// styles are cleared once.
    pub fn forget_annotations(&mut self, editor: oxide_ui::kit::WidgetId) -> bool {
        self.annotated_for.remove(&editor).is_some()
    }

    /// Annotate `job` on a worker thread, one run at a time. If the
    /// thread can't start, it's tried again later (a timed redraw, not a
    /// poll), up to [`ANNOTATE_TRIES`] times for that run; then the run is
    /// given up and its next edit tries again.
    pub fn annotate(
        &mut self,
        ext: &Arc<Extensions>,
        job: AnnotateJob,
        wake: impl Fn() + Send + 'static,
    ) -> AnnotateStart {
        self.start_annotating(ext, job, wake, |name, f| {
            std::thread::Builder::new().name(name.into()).spawn(f)
        })
    }

    /// [`Runner::annotate`], starting its thread with `spawn`.
    fn start_annotating(
        &mut self,
        ext: &Arc<Extensions>,
        job: AnnotateJob,
        wake: impl Fn() + Send + 'static,
        spawn: impl FnOnce(
            &str,
            Box<dyn FnOnce() + Send>,
        ) -> std::io::Result<std::thread::JoinHandle<()>>,
    ) -> AnnotateStart {
        if *self.annotating.lock().unwrap_or_else(|e| e.into_inner()) {
            return AnnotateStart::Busy;
        }
        *self.annotating.lock().unwrap_or_else(|e| e.into_inner()) = true;
        let made_for = AnnotatedFor {
            editor: job.editor,
            path: job.path.clone(),
            version: job.version,
            generation: oxide_ui::theme::generation(),
        };
        let editor = job.editor;
        let previous = self.annotated_for.insert(editor, made_for.clone());
        let (ext, busy, out) = (ext.clone(), self.annotating.clone(), self.annotated.clone());
        let this_run = made_for.clone();
        let spawned = spawn(
            "annotators",
            Box::new(move || {
                let rows = annotate_rows(&ext, &job);
                // Free before the result shows, so whoever takes it can
                // start the next run.
                *busy.lock().unwrap_or_else(|e| e.into_inner()) = false;
                if let Ok(mut o) = out.lock() {
                    o.push((made_for, rows));
                }
                wake();
            }),
        );
        if let Err(e) = spawned {
            eprintln!("annotators: couldn't start a thread: {e}");
            *self.annotating.lock().unwrap_or_else(|e| e.into_inner()) = false;
            let tries = match self.annotate_failed.take() {
                Some((run, n)) if run == this_run => n + 1,
                _ => 1,
            };
            if tries >= ANNOTATE_TRIES {
                // Given up for this run: it stays marked as done.
                self.annotate_retry = None;
                return AnnotateStart::GaveUp;
            }
            match previous {
                Some(p) => self.annotated_for.insert(editor, p),
                None => self.annotated_for.remove(&editor),
            };
            let when = Instant::now() + ANNOTATE_RETRY * tries;
            self.annotate_failed = Some((this_run, tries));
            self.annotate_retry = Some(when);
            return AnnotateStart::RetryAt(when);
        }
        self.annotate_failed = None;
        self.annotate_retry = None;
        AnnotateStart::Started
    }

    /// Editors no longer open: forgotten.
    pub fn keep_annotating(&mut self, open: &[oxide_ui::kit::WidgetId]) {
        self.annotated_for.retain(|e, _| open.contains(e));
    }

    /// Run `action` on `context` (the file at `version`).
    /// Run `action` for `source` on a worker: its update first (as
    /// IntelliJ does before performing), then the action if that leaves it
    /// enabled and shown. `versions` are the open files' text versions.
    pub fn run_action(
        &self,
        action: &ActionContribution,
        source: EventSource,
        versions: Vec<(PathBuf, u64)>,
        wake: impl Fn() + Send + 'static,
    ) {
        let (run, update, out) = (
            action.run.clone(),
            action.update.clone(),
            self.acted.clone(),
        );
        let title = action.title.clone();
        std::thread::Builder::new()
            .name("plugin action".into())
            .spawn(move || {
                let event = source.event();
                let on = update
                    .as_ref()
                    .is_none_or(|u| u(&event).is_ok_and(|p| p.enabled && p.visible));
                let outcome = on.then(|| run(&event));
                if let Ok(mut o) = out.lock() {
                    o.push(Acted {
                        title,
                        event,
                        versions,
                        outcome,
                    });
                }
                wake();
            })
            .ok();
    }

    /// Run `job`'s updates on the updates' thread. A job not started yet
    /// is dropped for a newer one that covers all of its (action, place)
    /// pairs; one for other places (a popup's, the editor's) still runs.
    pub fn update(&mut self, job: UpdateJob) {
        let job = match &self.updater {
            Some(tx) => match tx.send(job) {
                Ok(()) => return,
                Err(e) => e.0,
            },
            None => job,
        };
        let (tx, rx) = std::sync::mpsc::channel::<UpdateJob>();
        let out = self.updated.clone();
        let started = std::thread::Builder::new()
            .name("plugin action updates".into())
            .spawn(move || {
                let mut queue: Vec<UpdateJob> = Vec::new();
                loop {
                    if queue.is_empty() {
                        match rx.recv() {
                            Ok(job) => queue.push(job),
                            Err(_) => break,
                        }
                    }
                    while let Ok(newer) = rx.try_recv() {
                        queue.retain(|old| !newer.covers(old));
                        queue.push(newer);
                    }
                    let job = queue.remove(0);
                    let mut event = job.source.event();
                    let done: Vec<Updated> = job
                        .actions
                        .iter()
                        .map(|(a, place, u)| {
                            event.place = *place;
                            // An update that fails leaves its action
                            // disabled, not hidden: its title still says
                            // it's there.
                            let p = u(&event).unwrap_or_else(|e| {
                                eprintln!("{}: update: {e}", a.as_str());
                                Presentation {
                                    enabled: false,
                                    ..Presentation::default()
                                }
                            });
                            (a.clone(), *place, job.key, p)
                        })
                        .collect();
                    if let Ok(mut o) = out.lock() {
                        o.extend(done);
                    }
                    (job.wake)();
                }
            });
        if started.is_ok() {
            let _ = tx.send(job);
            self.updater = Some(tx);
        }
    }
}

/// Run every annotator that applies to `job`'s file (each given the leaf
/// kinds it asked for), and turn what they return into styled rows, later
/// annotators' over earlier ones'. Off the UI thread.
fn annotate_rows(ext: &Extensions, job: &AnnotateJob) -> crate::semantic::Rows {
    let text = job.rope.to_string();
    let mut styled: Vec<(Range<usize>, crate::syntax_theme::Highlight)> = Vec::new();
    // Each style key resolved once a run, for every annotator (prefix
    // fallback included), within the run's lookup budget. A key too long
    // is dropped before it's hashed, scanned or kept; a key past the
    // budget isn't kept either, so the cache holds at most
    // MAX_STYLE_LOOKUPS keys of at most MAX_STYLE_KEY bytes.
    let mut styles: std::collections::HashMap<String, Option<Highlight>> =
        std::collections::HashMap::new();
    let mut lookups = 0;
    for a in ext.annotators.iter().filter(|a| a.applies_to(&job.path)) {
        let kinds: Vec<&str> = a.tokens.iter().map(String::as_str).collect();
        let tokens = job
            .tree
            .as_ref()
            .map(|(tree, _)| {
                oxide_syntax::leaves_of(tree, &kinds)
                    .into_iter()
                    .map(|(r, k)| (r, k.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let input = AnnotateInput {
            path: job.path.clone(),
            language: job.tree.as_ref().map_or("", |(_, l)| l).to_string(),
            text: text.clone(),
            tokens,
        };
        match (a.annotate)(&input) {
            Ok(mut found) => {
                let room = MAX_ANNOTATIONS.saturating_sub(styled.len());
                if found.len() > room {
                    eprintln!(
                        "annotator {}: {} annotations, only {room} drawn",
                        a.name,
                        found.len()
                    );
                    found.truncate(room);
                }
                // Ranges checked first, then the key's length, before
                // any lookup.
                let mut over_budget = false;
                for n in &found {
                    let ok = n.bytes.start < n.bytes.end
                        && n.bytes.end <= text.len()
                        && text.is_char_boundary(n.bytes.start)
                        && text.is_char_boundary(n.bytes.end);
                    if !ok || n.style.len() > MAX_STYLE_KEY {
                        continue;
                    }
                    let style = match styles.get(n.style.as_str()) {
                        Some(h) => *h,
                        None => {
                            let cost = n.style.matches('.').count() + 1;
                            if lookups + cost > MAX_STYLE_LOOKUPS {
                                over_budget = true;
                                continue;
                            }
                            let h = {
                                lookups += cost;
                                // Colors and styles only: a comment's
                                // style protects it from the layers above
                                // (the server's marks), which an
                                // annotation in that style mustn't.
                                crate::syntax_theme::capture_style(&n.style).map(|h| Highlight {
                                    protect: false,
                                    ..h
                                })
                            };
                            styles.insert(n.style.clone(), h);
                            h
                        }
                    };
                    if let Some(h) = style {
                        styled.push((n.bytes.clone(), h));
                    }
                }
                if over_budget {
                    eprintln!(
                        "annotator {}: over {MAX_STYLE_LOOKUPS} style lookups, the rest left plain",
                        a.name
                    );
                }
            }
            Err(e) => eprintln!("annotator {}: {e}", a.name),
        }
    }
    let (rows, cut) = crate::semantic::byte_rows(&job.rope, styled, MAX_ANNOTATION_PIECES);
    if cut {
        eprintln!(
            "annotators: {}: over {MAX_ANNOTATION_PIECES} styled pieces, the rest left out",
            job.path.display()
        );
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wait_for<T>(slot: &Arc<Mutex<Vec<T>>>) -> Vec<T> {
        for _ in 0..200 {
            let got: Vec<T> = slot.lock().unwrap().drain(..).collect();
            if !got.is_empty() {
                return got;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("nothing came back");
    }

    #[test]
    fn annotators_style_rows_off_the_ui_thread() {
        let ext = Arc::new(Extensions {
            annotators: vec![AnnotatorContribution {
                name: "words".into(),
                extensions: Vec::new(),
                tokens: Vec::new(),
                annotate: Arc::new(|input| {
                    assert!(input.tokens.is_empty());
                    let mut out: Vec<Annotation> = input
                        .text
                        .match_indices("fn")
                        .map(|(i, m)| Annotation {
                            bytes: i..i + m.len(),
                            style: "keyword".into(),
                        })
                        .collect();
                    out.push(Annotation {
                        bytes: 0..999,
                        style: "keyword".into(),
                    });
                    out.push(Annotation {
                        bytes: 6..7, // inside "é"
                        style: "keyword".into(),
                    });
                    Ok(out)
                }),
            }],
            ..Extensions::default()
        });
        let mut r = Runner::default();
        let mut tree = oxide_ui::kit::WidgetTree::new();
        let editor = tree.add(oxide_ui::kit::widgets::Panel::new(
            oxide_ui::kit::taffy::Style::default(),
        ));
        let path = PathBuf::from("/p/a.x");
        assert!(r.wants_annotations(&ext, editor, &path, 1));
        let job = AnnotateJob {
            editor,
            path: path.clone(),
            version: 1,
            rope: oxide_syntax::Rope::from_str("a\nfn é fn\n"),
            tree: None,
        };
        assert_eq!(r.annotate(&ext, job, || {}), AnnotateStart::Started);
        assert!(!r.wants_annotations(&ext, editor, &path, 1));
        let got = wait_for(&r.annotated);
        // Done with that version; a new one wants a run, as does the same
        // text under another name (a rename).
        assert!(!r.wants_annotations(&ext, editor, &path, 1));
        assert!(r.wants_annotations(&ext, editor, &path, 2));
        assert!(r.wants_annotations(&ext, editor, Path::new("/p/b.x"), 1));
        let (made_for, rows) = &got[0];
        assert_eq!(
            (made_for.version, made_for.path.as_path()),
            (1, path.as_path())
        );
        let keyword = crate::syntax_theme::capture_style("keyword").unwrap();
        assert!(rows[0].is_empty());
        assert_eq!(rows[1], [(0..2, keyword), (6..8, keyword)]);
        // Renamed to a file no annotator takes: forgotten once, so its
        // styles are cleared once.
        assert!(r.forget_annotations(editor));
        assert!(!r.forget_annotations(editor));
    }

    /// A thread that can't start is tried again, three times for each run
    /// (a new version gets its own), and then given up, so the caller
    /// goes on to the next editor.
    #[test]
    fn annotation_retries_are_per_run() {
        let ext = Arc::new(Extensions {
            annotators: vec![AnnotatorContribution {
                name: "none".into(),
                extensions: Vec::new(),
                tokens: Vec::new(),
                annotate: Arc::new(|_| Ok(Vec::new())),
            }],
            ..Extensions::default()
        });
        let mut r = Runner::default();
        let mut tree = oxide_ui::kit::WidgetTree::new();
        let editor = tree.add(oxide_ui::kit::widgets::Panel::new(
            oxide_ui::kit::taffy::Style::default(),
        ));
        let path = PathBuf::from("/p/a.x");
        let job = |version| AnnotateJob {
            editor,
            path: path.clone(),
            version,
            rope: oxide_syntax::Rope::from_str("a"),
            tree: None,
        };
        let fail = |_: &str, _: Box<dyn FnOnce() + Send>| Err(std::io::Error::other("no threads"));
        let retry = |s| matches!(s, AnnotateStart::RetryAt(_));
        // Version 1 fails once; version 2 still gets three tries.
        assert!(retry(r.start_annotating(&ext, job(1), || {}, fail)));
        assert!(retry(r.start_annotating(&ext, job(2), || {}, fail)));
        assert!(retry(r.start_annotating(&ext, job(2), || {}, fail)));
        // Waiting for the retry's time: not wanted yet.
        assert!(!r.wants_annotations(&ext, editor, &path, 2));
        assert_eq!(
            r.start_annotating(&ext, job(2), || {}, fail),
            AnnotateStart::GaveUp
        );
        // Given up: done until the next edit, which is wanted at once.
        assert!(!r.wants_annotations(&ext, editor, &path, 2));
        assert!(r.wants_annotations(&ext, editor, &path, 3));
    }

    /// An annotator's style keys can't make the host do unbounded work:
    /// a key too long is dropped, lookups stop at the run's budget, and
    /// a normal dotted key still falls back to its prefix.
    #[test]
    fn annotation_style_keys_are_bounded() {
        let ext = Arc::new(Extensions {
            annotators: vec![AnnotatorContribution {
                name: "keys".into(),
                extensions: Vec::new(),
                tokens: Vec::new(),
                annotate: Arc::new(|_| {
                    let at = |i: usize, style: String| Annotation {
                        bytes: i..i + 1,
                        style,
                    };
                    let mut out = vec![
                        at(0, "keyword.rainbow".into()),
                        at(1, format!("{}x", "x.".repeat(100_000))),
                    ];
                    // Distinct keys past the budget, then a known one.
                    out.extend((0..MAX_STYLE_LOOKUPS).map(|i| at(2, format!("k{i}"))));
                    out.push(at(3, "string".into()));
                    Ok(out)
                }),
            }],
            ..Extensions::default()
        });
        let mut tree = oxide_ui::kit::WidgetTree::new();
        let editor = tree.add(oxide_ui::kit::widgets::Panel::new(
            oxide_ui::kit::taffy::Style::default(),
        ));
        let job = AnnotateJob {
            editor,
            path: PathBuf::from("/p/a.x"),
            version: 1,
            rope: oxide_syntax::Rope::from_str("abcd"),
            tree: None,
        };
        let started = Instant::now();
        let rows = annotate_rows(&ext, &job);
        assert!(started.elapsed() < Duration::from_secs(2));
        let keyword = crate::syntax_theme::capture_style("keyword").unwrap();
        assert_eq!(rows[0], [(0..1, keyword)]);
    }

    /// A key one annotator resolved costs nothing for the next: the
    /// cache is the run's, not each annotator's.
    #[test]
    fn annotation_style_cache_is_the_runs() {
        let annotator = |name: &str, f: AnnotateFn| AnnotatorContribution {
            name: name.into(),
            extensions: Vec::new(),
            tokens: Vec::new(),
            annotate: f,
        };
        let ext = Arc::new(Extensions {
            annotators: vec![
                annotator(
                    "first",
                    Arc::new(|_| {
                        let mut out: Vec<Annotation> = (0..MAX_STYLE_LOOKUPS - 1)
                            .map(|i| Annotation {
                                bytes: 0..1,
                                style: format!("k{i}"),
                            })
                            .collect();
                        out.push(Annotation {
                            bytes: 0..1,
                            style: "keyword".into(),
                        });
                        Ok(out)
                    }),
                ),
                annotator(
                    "second",
                    Arc::new(|_| {
                        Ok(vec![Annotation {
                            bytes: 1..2,
                            style: "keyword".into(),
                        }])
                    }),
                ),
            ],
            ..Extensions::default()
        });
        let mut tree = oxide_ui::kit::WidgetTree::new();
        let editor = tree.add(oxide_ui::kit::widgets::Panel::new(
            oxide_ui::kit::taffy::Style::default(),
        ));
        let job = AnnotateJob {
            editor,
            path: PathBuf::from("/p/a.x"),
            version: 1,
            rope: oxide_syntax::Rope::from_str("ab"),
            tree: None,
        };
        let keyword = crate::syntax_theme::capture_style("keyword").unwrap();
        assert_eq!(
            annotate_rows(&ext, &job)[0],
            [(0..1, keyword), (1..2, keyword)]
        );
    }

    /// An action runs on a worker for its event, after its update; one
    /// its update turns off doesn't run.
    #[test]
    fn actions_run_after_their_update() {
        let a = ActionContribution {
            action: Action::new("plugin.test.upper"),
            title: "Upper".into(),
            keys: None,
            menu: MenuPlace::Code,
            places: vec![ActionPlace::EditorPopup],
            icon: None,
            extensions: Vec::new(),
            // Enabled with a selection.
            update: Some(Arc::new(|e: &ActionEvent| {
                Ok(Presentation {
                    enabled: e.carets.iter().any(|c| !c.selection.is_empty()),
                    ..Presentation::default()
                })
            })),
            run: Arc::new(|e: &ActionEvent| {
                let f = e.file.as_ref().unwrap();
                let text = f.text.as_deref().unwrap();
                let r = e.carets[0].selection.clone();
                Ok(ActionOutcome {
                    edits: vec![(f.path.clone(), vec![(r.clone(), text[r].to_uppercase())])],
                    ..Default::default()
                })
            }),
        };
        let source = |sel: Range<usize>| EventSource {
            place: ActionPlace::EditorPopup,
            root: "/p".into(),
            file: Some(("/p/a.txt".into(), oxide_syntax::Rope::from_str("hello"))),
            language: String::new(),
            carets: vec![Caret {
                offset: sel.end,
                selection: sel,
            }],
            selected: Vec::new(),
            stamps: Vec::new(),
        };
        let r = Runner::default();
        r.run_action(&a, source(0..2), vec![("/p/a.txt".into(), 7)], || {});
        let got = wait_for(&r.acted);
        assert_eq!(got[0].versions, [("/p/a.txt".into(), 7)]);
        assert_eq!(
            got[0].event.file.as_ref().unwrap().text.as_deref(),
            Some("hello")
        );
        assert_eq!(
            got[0].outcome.as_ref().unwrap().as_ref().unwrap().edits,
            [("/p/a.txt".into(), vec![(0..2, "HE".to_string())])]
        );
        r.run_action(&a, source(1..1), Vec::new(), || {});
        let got = wait_for(&r.acted);
        assert!(got[0].outcome.is_none());
    }

    /// Updates run on their own thread, each at its place, the results
    /// keyed by the event they were for.
    #[test]
    fn updates_come_back_keyed() {
        let mut r = Runner::default();
        let update: UpdateFn = Arc::new(|e: &ActionEvent| {
            Ok(Presentation {
                title: Some(format!("{:?}", e.place)),
                ..Presentation::default()
            })
        });
        let source = EventSource {
            place: ActionPlace::MainMenu,
            root: "/p".into(),
            file: None,
            language: String::new(),
            carets: Vec::new(),
            selected: Vec::new(),
            stamps: Vec::new(),
        };
        let a = Action::new("plugin.test.a");
        r.update(UpdateJob {
            key: 42,
            source,
            actions: vec![
                (a.clone(), ActionPlace::MainMenu, update.clone()),
                (a.clone(), ActionPlace::MainToolbar, update),
            ],
            wake: Box::new(|| {}),
        });
        let mut got = Vec::new();
        for _ in 0..500 {
            got.extend(r.updated.lock().unwrap().drain(..));
            if got.len() == 2 {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].1, ActionPlace::MainToolbar);
        assert_eq!(got[1].2, 42);
        assert_eq!(got[1].3.title.as_deref(), Some("MainToolbar"));
    }

    /// A queued update is dropped only for a newer one doing all its work:
    /// the editor's isn't for a popup's.
    #[test]
    fn a_newer_update_replaces_only_what_it_covers() {
        let update: UpdateFn = Arc::new(|_: &ActionEvent| Ok(Presentation::default()));
        let a = Action::new("plugin.test.a");
        let job = |places: &[ActionPlace]| UpdateJob {
            key: 1,
            source: EventSource {
                place: ActionPlace::MainMenu,
                root: "/p".into(),
                file: None,
                language: String::new(),
                carets: Vec::new(),
                selected: Vec::new(),
                stamps: Vec::new(),
            },
            actions: places
                .iter()
                .map(|p| (a.clone(), *p, update.clone()))
                .collect(),
            wake: Box::new(|| {}),
        };
        let editor = job(&[ActionPlace::MainMenu, ActionPlace::EditorPopup]);
        let popup = job(&[ActionPlace::ProjectViewPopup]);
        assert!(!popup.covers(&editor));
        assert!(!editor.covers(&popup));
        assert!(editor.covers(&job(&[ActionPlace::EditorPopup])));
        assert!(editor.covers(&job(&[ActionPlace::MainMenu, ActionPlace::EditorPopup])));
    }
}
