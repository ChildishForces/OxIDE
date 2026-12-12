//! Inspections and actions contributed as code (ADR 0018, D-380): a
//! plugin's, run on worker threads. The workbench doesn't know where they
//! come from: a plugin's WASM component, or built-in Rust.
//!
//! - An **inspection** looks at a file's text and returns problems; they
//!   show as squiggles and in the Problems view, with a language server's.
//!   The active file is inspected when it opens and after edits pause.
//! - An **action** runs on the active file (its text and selection) and
//!   returns edits, applied as one undo step, and a message.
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
    WeakWarning,
}

/// A problem found: `bytes` in the file's text.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub bytes: Range<usize>,
    pub severity: Severity,
    pub message: String,
}

pub type InspectFn = Arc<dyn Fn(&Path, &str) -> Result<Vec<Problem>, String> + Send + Sync>;

pub struct InspectionContribution {
    /// Shown with its problems (their source).
    pub name: String,
    /// The files it looks at (all, if empty).
    pub extensions: Vec<String>,
    pub inspect: InspectFn,
}

/// What an action runs on.
#[derive(Clone, Debug, PartialEq)]
pub struct ActionContext {
    pub path: PathBuf,
    pub text: String,
    /// Bytes.
    pub selection: Range<usize>,
}

/// What it did: edits (bytes, in the text it was given) and a message.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ActionOutcome {
    pub edits: Vec<(Range<usize>, String)>,
    pub message: Option<String>,
}

pub type ActionFn = Arc<dyn Fn(ActionContext) -> Result<ActionOutcome, String> + Send + Sync>;

/// Which menu shows an action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuPlace {
    Code,
    Edit,
    None,
}

pub struct ActionContribution {
    pub action: Action,
    pub title: String,
    /// As the keymap writes them (`cmd+alt+s`).
    pub keys: Option<String>,
    pub menu: MenuPlace,
    /// The files it applies to (all, if empty).
    pub extensions: Vec<String>,
    pub run: ActionFn,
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
    pub inspections: Vec<InspectionContribution>,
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

/// How long typing must pause before the file is inspected again.
pub const INSPECT_AFTER: Duration = Duration::from_millis(400);

/// Inspections' results for a file: the version of the text they're for,
/// and (inspection name, problem) pairs.
pub type Inspected = (u64, Vec<(String, Problem)>);

/// A finished action: the file, its text version, and what came back.
pub type Acted = (PathBuf, u64, Result<ActionOutcome, String>);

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

/// A file's inspection state.
struct File {
    /// The text version last seen, and when it was first seen.
    seen: u64,
    changed: Instant,
    /// The version last inspected (or found to need none).
    sent: Option<u64>,
}

/// Runs inspections and actions off the UI thread; results come back
/// through shared slots and a wake.
#[derive(Default)]
pub struct Runner {
    files: std::collections::HashMap<PathBuf, File>,
    busy: Arc<Mutex<bool>>,
    /// Finished inspections: (path, version, problems).
    pub inspected: Arc<Mutex<Vec<(PathBuf, Inspected)>>>,
    /// A finished action: (path, version, outcome).
    pub acted: Arc<Mutex<Vec<Acted>>>,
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
    /// The active file is at `version`: inspect it if that's new and
    /// typing has paused (a file just opened goes at once), and no
    /// inspection is running. Returns when to look again, if waiting.
    pub fn maybe_inspect(
        &mut self,
        ext: &Arc<Extensions>,
        path: &Path,
        version: u64,
        text: impl FnOnce() -> String,
        wake: impl Fn() + Send + 'static,
    ) -> Option<Instant> {
        let now = Instant::now();
        let f = self.files.entry(path.to_path_buf()).or_insert(File {
            seen: version,
            changed: now.checked_sub(INSPECT_AFTER).unwrap_or(now),
            sent: None,
        });
        if f.seen != version {
            f.seen = version;
            f.changed = now;
        }
        if f.sent == Some(version) {
            return None;
        }
        if !ext.inspections.iter().any(|i| applies(&i.extensions, path)) {
            f.sent = Some(version);
            return None;
        }
        let due = f.changed + INSPECT_AFTER;
        if now < due {
            return Some(due);
        }
        if *self.busy.lock().unwrap_or_else(|e| e.into_inner()) {
            return Some(now + Duration::from_millis(100));
        }
        f.sent = Some(version);
        *self.busy.lock().unwrap_or_else(|e| e.into_inner()) = true;
        let (ext, path, text) = (ext.clone(), path.to_path_buf(), text());
        let (busy, out) = (self.busy.clone(), self.inspected.clone());
        std::thread::Builder::new()
            .name("inspections".into())
            .spawn(move || {
                let mut found = Vec::new();
                for i in ext
                    .inspections
                    .iter()
                    .filter(|i| applies(&i.extensions, &path))
                {
                    match (i.inspect)(&path, &text) {
                        Ok(ps) => found.extend(ps.into_iter().map(|p| (i.name.clone(), p))),
                        Err(e) => eprintln!("inspection {}: {e}", i.name),
                    }
                }
                if let Ok(mut o) = out.lock() {
                    o.push((path, (version, found)));
                }
                *busy.lock().unwrap_or_else(|e| e.into_inner()) = false;
                wake();
            })
            .ok();
        None
    }

    /// Files no longer open: forgotten.
    pub fn keep_only(&mut self, open: &[&Path]) {
        self.files.retain(|p, _| open.contains(&p.as_path()));
    }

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
    pub fn run_action(
        &self,
        action: &ActionContribution,
        context: ActionContext,
        version: u64,
        wake: impl Fn() + Send + 'static,
    ) {
        let (run, out) = (action.run.clone(), self.acted.clone());
        std::thread::Builder::new()
            .name("plugin action".into())
            .spawn(move || {
                let path = context.path.clone();
                let r = run(context);
                if let Ok(mut o) = out.lock() {
                    o.push((path, version, r));
                }
                wake();
            })
            .ok();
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

    fn todo_inspection() -> Arc<Extensions> {
        Arc::new(Extensions {
            inspections: vec![InspectionContribution {
                name: "TODOs".into(),
                extensions: vec!["txt".into()],
                inspect: Arc::new(|_, text| {
                    Ok(text
                        .match_indices("TODO")
                        .map(|(i, m)| Problem {
                            bytes: i..i + m.len(),
                            severity: Severity::WeakWarning,
                            message: "A TODO".into(),
                        })
                        .collect())
                }),
            }],
            actions: Vec::new(),
            annotators: Vec::new(),
        })
    }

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

    /// A new file is inspected at once; edits wait for a pause; other
    /// files' extensions are left alone.
    #[test]
    fn inspections_run_off_the_ui_thread() {
        let ext = todo_inspection();
        let mut r = Runner::default();
        let p = Path::new("/p/a.txt");
        assert_eq!(r.maybe_inspect(&ext, p, 1, || "x TODO".into(), || {}), None);
        let got = wait_for(&r.inspected);
        assert_eq!(got[0].1.0, 1);
        assert_eq!(got[0].1.1[0].1.bytes, 2..6);
        // An edit: not until the pause.
        assert!(
            r.maybe_inspect(&ext, p, 2, || "TODO".into(), || {})
                .is_some()
        );
        assert!(
            r.maybe_inspect(&ext, p, 3, || "TODO".into(), || {})
                .is_some()
        );
        // Another kind of file: nothing.
        assert_eq!(
            r.maybe_inspect(&ext, Path::new("/p/a.rs"), 1, || "TODO".into(), || {}),
            None
        );
        assert!(r.inspected.lock().unwrap().is_empty());
    }

    /// Annotators (D-1797046249): run once per text version and theme,
    /// one run at a time, their ranges styled by key and split into rows;
    /// a range outside the text or inside a character is dropped.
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

    #[test]
    fn actions_run_and_report() {
        let a = ActionContribution {
            action: Action::new("plugin.test.upper"),
            title: "Upper".into(),
            keys: None,
            menu: MenuPlace::Code,
            extensions: Vec::new(),
            run: Arc::new(|c| {
                Ok(ActionOutcome {
                    edits: vec![(c.selection.clone(), c.text[c.selection].to_uppercase())],
                    message: None,
                })
            }),
        };
        let r = Runner::default();
        r.run_action(
            &a,
            ActionContext {
                path: "/p/a.txt".into(),
                text: "hello".into(),
                selection: 0..2,
            },
            7,
            || {},
        );
        let got = wait_for(&r.acted);
        assert_eq!(got[0].1, 7);
        assert_eq!(got[0].2.as_ref().unwrap().edits, [(0..2, "HE".to_string())]);
    }
}
