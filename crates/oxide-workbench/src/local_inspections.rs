//! Inspections OxIDE runs itself (D-710): each open file whose
//! contributions have a local pass ([`InspectionContribution::local`]) is
//! inspected on a worker once its text has rested a moment, and again when
//! the profile changes or a contributor asks (a word was saved: every
//! file; a download one file's pass waited for came: that file alone, a
//! moment after the last such answer, D-728). What's found joins the file's other problems
//! (`Analysis::set_local`), and its fixes are kept for ⌥⏎ while the text
//! is the one inspected.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::inspections::{Fix, Found, InspectionContribution, LocalRequest, Resolver};

/// How long the text rests before it's inspected.
const REST: Duration = Duration::from_millis(250);
/// Files bigger than this aren't inspected locally.
const MAX_BYTES: usize = 4 << 20;
/// Runs at once, over all files: one per file at most, and a newer text
/// waits for the file's run to finish (then only the latest is run).
const MAX_WORKERS: usize = 4;

/// What a run was for: the text's version, the generation, the file's own
/// asks, the Inspect Code run whose profile was used with the window's
/// (its id; 0 for none), and the file's path (hashed: a rename keeps the
/// editor and version).
type Key = (u64, u64, u64, u64, u64);

fn path_hash(path: &Path) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut h);
    h.finish()
}

/// An Inspect Code run's editors (each with whether it's the run's own),
/// its profile, and its id (another run, or the profile changed: another
/// id).
#[derive(Clone, Copy)]
pub struct RunProfile<'a> {
    /// Its editors, each with whether it's the run's own (hidden): a map,
    /// as every open file is looked up in it each frame.
    pub editors: &'a HashMap<WidgetId, bool>,
    /// Its profile, when it isn't the window's.
    pub resolver: Option<&'a std::rc::Rc<Resolver>>,
    /// Which run and profile: a new id runs its files again.
    pub id: u64,
    /// In its own editors, only these inspections are asked for (Code
    /// Cleanup's, Run Inspection by Name's one): a plugin's check that
    /// can't take part isn't called.
    pub only: Option<&'a Arc<HashSet<String>>>,
}

/// A finished run: the editor, what it was for, and what each source
/// found.
type Done = (
    WidgetId,
    Key,
    Vec<(&'static str, Vec<Found>)>,
    Vec<(usize, String)>,
    Vec<(String, String)>,
);

/// What a run found, to show: the editor and each source's problems.
pub type Shown = (WidgetId, Vec<(&'static str, Vec<oxide_lsp::Diagnostic>)>);

/// A problem's fixes, where it is (bytes in the text inspected).
#[derive(Clone)]
pub struct LocalFixes {
    pub range: Range<usize>,
    pub id: String,
    #[allow(dead_code)]
    pub message: String,
    pub fixes: Vec<Fix>,
}

pub struct LocalRunner {
    pub contributions: Vec<InspectionContribution>,
    /// Bumped to inspect every file again.
    generation: Arc<AtomicU64>,
    tx: Sender<Done>,
    rx: Receiver<Done>,
    /// Per editor: what its last run was started for.
    asked: HashMap<WidgetId, Key>,
    /// Checks of each editor's last finished run that couldn't be done:
    /// (inspection id, why).
    failed: HashMap<WidgetId, Vec<(String, String)>>,
    /// Editors whose text is too big to inspect ([`MAX_BYTES`]): counted
    /// as done, but not inspected.
    too_big: std::collections::HashSet<WidgetId>,
    /// The editors closed ones were last forgotten for (a hash of their
    /// ids): pruning waits for them to change.
    pruned_for: Option<u64>,
    /// Per editor: what its last finished run was for.
    finished: HashMap<WidgetId, Key>,
    /// Per editor: what a run should be for now (it may be waiting for a
    /// worker, or to rest).
    wanted: HashMap<WidgetId, Key>,
    /// Editors with a run going.
    busy: std::collections::HashSet<WidgetId>,
    /// Per editor: how many times its passes asked for another look (a
    /// download they waited for came), and when last (D-728).
    again_for: Arc<Mutex<HashMap<WidgetId, (u64, Instant)>>>,
    resting: HashMap<WidgetId, (u64, Instant)>,
    /// What each editor's runs found, with fixes: for the version.
    pub fixes: HashMap<WidgetId, (u64, Vec<LocalFixes>)>,
    /// Sources each editor has had problems from (cleared when a run
    /// finds none).
    sources: HashMap<WidgetId, Vec<&'static str>>,
    /// Wakes the UI when a contributor asks for another look.
    wake: Arc<Mutex<Option<oxide_ui::Waker>>>,
    /// The passes' inlay hints for each editor that got new ones (D-720),
    /// for the workbench to take.
    pub hints: Vec<(WidgetId, Vec<oxide_editor::Inlay>)>,
}

impl Default for LocalRunner {
    fn default() -> Self {
        let (tx, rx) = channel();
        Self {
            contributions: Vec::new(),
            generation: Arc::default(),
            tx,
            rx,
            asked: HashMap::new(),
            failed: HashMap::new(),
            too_big: Default::default(),
            pruned_for: None,
            finished: HashMap::new(),
            wanted: HashMap::new(),
            busy: Default::default(),
            again_for: Arc::default(),
            resting: HashMap::new(),
            fixes: HashMap::new(),
            sources: HashMap::new(),
            wake: Arc::default(),
            hints: Vec::new(),
        }
    }
}

impl LocalRunner {
    /// Inspect every file again (the profile changed).
    pub fn again(&self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// What a contributor calls to have the files inspected again.
    pub fn again_handle(&self) -> Arc<dyn Fn() + Send + Sync> {
        let generation = self.generation.clone();
        let wake = self.wake.clone();
        Arc::new(move || {
            generation.fetch_add(1, Ordering::Relaxed);
            if let Ok(w) = wake.lock()
                && let Some(w) = w.as_ref()
            {
                w.wake();
            }
        })
    }

    /// What one editor's passes call to have that file looked at again
    /// (a download they waited for came): the others aren't (D-728).
    fn again_handle_for(&self, editor: WidgetId) -> Arc<dyn Fn() + Send + Sync> {
        let again = self.again_for.clone();
        let wake = self.wake.clone();
        Arc::new(move || {
            if let Ok(mut a) = again.lock() {
                let e = a.entry(editor).or_insert((0, Instant::now()));
                e.0 += 1;
                e.1 = Instant::now();
            }
            if let Ok(w) = wake.lock()
                && let Some(w) = w.as_ref()
            {
                w.wake();
            }
        })
    }

    fn hint_passes(&self, path: &Path) -> Vec<crate::inspections::LocalHints> {
        self.contributions
            .iter()
            .filter(|c| c.applies(path))
            .filter_map(|c| c.hints.clone())
            .collect()
    }

    fn passes(&self, path: &Path) -> Vec<(&'static str, crate::inspections::LocalInspect)> {
        self.contributions
            .iter()
            .filter(|c| c.applies(path))
            .filter_map(|c| c.local.clone())
            .collect()
    }

    /// Each frame and wake: start runs for open files whose text rested,
    /// and take finished ones. Returns what finished, for the workbench to
    /// show; `Some(deadline)` when a file is still resting. `run`: an
    /// Inspect Code run's editors (each with whether it's the run's own,
    /// hidden, editor) and profile. In the run's own editors only its
    /// profile counts; in an open one a pass runs when either has it on
    /// (each shows what's found through its own profile).
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        tree: &mut WidgetTree,
        docs: &[(WidgetId, PathBuf)],
        root: &Path,
        resolver: &std::rc::Rc<Resolver>,
        run: Option<RunProfile<'_>>,
        waker: Option<&oxide_ui::Waker>,
    ) -> (Vec<Shown>, Option<Instant>) {
        // Finished runs first, so their files can start again.
        let mut out = self.take_finished(tree, docs, resolver);
        if let (Some(w), Ok(mut slot)) = (waker, self.wake.lock())
            && slot.is_none()
        {
            *slot = Some(w.clone());
        }
        let generation = self.generation.load(Ordering::Relaxed);
        let mut due: Option<Instant> = None;
        if !self
            .contributions
            .iter()
            .any(|c| c.local.is_some() || c.hints.is_some())
        {
            return (out, None);
        }
        let now = Instant::now();
        let again_for: HashMap<WidgetId, (u64, Instant)> =
            self.again_for.lock().map(|a| a.clone()).unwrap_or_default();
        for (editor, path) in docs {
            let passes = self.passes(path);
            let hint_passes = self.hint_passes(path);
            if passes.is_empty() && hint_passes.is_empty() {
                // Renamed to a file none inspects: what was found goes,
                // and no check of it failed.
                self.failed.remove(editor);
                self.too_big.remove(editor);
                if let Some(before) = self.sources.remove(editor) {
                    self.fixes.remove(editor);
                    self.asked.remove(editor);
                    self.finished.remove(editor);
                    self.wanted.remove(editor);
                    out.push((
                        *editor,
                        before.into_iter().map(|s| (s, Vec::new())).collect(),
                    ));
                }
                continue;
            }
            let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(*editor) else {
                continue;
            };
            let version = e.buffer.version();
            let (own, own_at) = again_for.get(editor).copied().unwrap_or((0, now));
            // In an Inspect Code run: whether it's the run's own editor,
            // and the run (its profile cloned only when a run starts).
            let in_run = run.and_then(|r| r.editors.get(editor).map(|own| (*own, r)));
            let run_only = in_run.is_some_and(|(own, _)| own);
            let key = (
                version,
                generation,
                own,
                in_run.map_or(0, |(_, r)| r.id),
                path_hash(path),
            );
            self.wanted.insert(*editor, key);
            if self.asked.get(editor) == Some(&key) {
                continue;
            }
            // One run a file at a time, and only so many at once: the
            // latest text goes when they finish.
            if self.busy.contains(editor) || self.busy.len() >= MAX_WORKERS {
                continue;
            }
            // Asked again by its own passes alone: a moment after the last
            // ask, so answers coming one after another make one run.
            if self.asked.get(editor).is_some_and(|a| {
                (a.0, a.1, a.3, a.4) == (key.0, key.1, key.3, key.4) && a.2 != key.2
            }) && now < own_at + REST
            {
                let at = own_at + REST;
                due = Some(due.map_or(at, |d| d.min(at)));
                continue;
            }
            // Rested: the same version a moment (the first look at once).
            let first = !self.asked.contains_key(editor);
            let since = match self.resting.get(editor) {
                Some((v, t)) if *v == version => *t,
                _ => {
                    self.resting.insert(*editor, (version, now));
                    now
                }
            };
            if !first && now < since + REST {
                let at = since + REST;
                due = Some(due.map_or(at, |d| d.min(at)));
                continue;
            }
            if e.buffer.rope().len_bytes() > MAX_BYTES {
                // Too big: not inspected, which counts as done, and what
                // was found in its smaller text goes.
                self.asked.insert(*editor, key);
                self.finished.insert(*editor, key);
                self.fixes.remove(editor);
                self.failed.remove(editor);
                self.too_big.insert(*editor);
                if let Some(before) = self.sources.remove(editor) {
                    out.push((
                        *editor,
                        before.into_iter().map(|s| (s, Vec::new())).collect(),
                    ));
                }
                continue;
            }
            self.asked.insert(*editor, key);
            self.busy.insert(*editor);
            self.too_big.remove(editor);
            let text = e.buffer.text();
            let tx = self.tx.clone();
            let (editor, path, root) = (*editor, path.clone(), root.to_path_buf());
            let resolver = Resolver::clone(resolver);
            let run_resolver = in_run.and_then(|(_, r)| r.resolver.map(|r| Resolver::clone(r)));
            let only = in_run
                .filter(|(own, _)| *own)
                .and_then(|(_, r)| r.only.cloned());
            let again = self.again_handle_for(editor);
            let waker = waker.cloned();
            if std::thread::Builder::new()
                .name("local-inspections".into())
                .spawn(move || {
                    // Per scope too (D-724), in either profile.
                    let enabled = |id: &str| {
                        if only.as_ref().is_some_and(|o| !o.contains(id)) {
                            return false;
                        }
                        match &run_resolver {
                            Some(r) if run_only => r.enabled_in(id, &path),
                            Some(r) => r.enabled_in(id, &path) || resolver.enabled_in(id, &path),
                            None => resolver.enabled_in(id, &path),
                        }
                    };
                    let failures = Mutex::new(Vec::new());
                    let failed = |id: &str, why: String| {
                        if let Ok(mut f) = failures.lock() {
                            f.push((id.to_string(), why));
                        }
                    };
                    let req = LocalRequest {
                        path: &path,
                        text: &text,
                        root: &root,
                        enabled: &enabled,
                        wake: again,
                        failed: &failed,
                    };
                    let found = passes
                        .iter()
                        .map(|(source, run)| {
                            let mut f = run(&req);
                            f.retain(|x| enabled(&x.id));
                            (*source, f)
                        })
                        .collect();
                    let hints = hint_passes.iter().flat_map(|h| h(&req)).collect();
                    let failures = failures.into_inner().unwrap_or_default();
                    let _ = tx.send((editor, key, found, hints, failures));
                    if let Some(w) = waker {
                        w.wake();
                    }
                })
                .is_err()
            {
                self.busy.remove(&editor);
            }
        }
        // Closed editors forgotten, only when the editors changed (they're
        // the same frame after frame), through a set.
        let docs_now = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            docs.len().hash(&mut h);
            for (d, _) in docs {
                d.hash(&mut h);
            }
            h.finish()
        };
        if self.pruned_for != Some(docs_now) {
            self.pruned_for = Some(docs_now);
            let open: HashSet<WidgetId> = docs.iter().map(|(d, _)| *d).collect();
            self.asked.retain(|e, _| open.contains(e));
            if let Ok(mut a) = self.again_for.lock() {
                a.retain(|e, _| open.contains(e));
            }
            self.resting.retain(|e, _| open.contains(e));
            self.fixes.retain(|e, _| open.contains(e));
            self.finished.retain(|e, _| open.contains(e));
            self.wanted.retain(|e, _| open.contains(e));
            self.failed.retain(|e, _| open.contains(e));
            self.too_big.retain(|e| open.contains(e));
        }
        (out, due)
    }

    /// The runs that finished: those for what their editor was last asked
    /// for, and still its text, to show.
    fn take_finished(
        &mut self,
        tree: &mut WidgetTree,
        docs: &[(WidgetId, PathBuf)],
        resolver: &std::rc::Rc<Resolver>,
    ) -> Vec<Shown> {
        let mut out = Vec::new();
        while let Ok((editor, key, found, hints, failures)) = self.rx.try_recv() {
            self.busy.remove(&editor);
            // A run for an older ask (another generation: the profile
            // changed since) isn't shown; the newer one is coming.
            if self.asked.get(&editor) != Some(&key) {
                continue;
            }
            // Nor one for the path it had before a rename (the rename
            // keeps the editor and its version): the run for its new path
            // is asked next.
            let Some(path) = docs
                .iter()
                .find(|(d, _)| *d == editor)
                .map(|(_, p)| p.clone())
                .filter(|p| path_hash(p) == key.4)
            else {
                continue;
            };
            let version = key.0;
            let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(editor) else {
                continue;
            };
            if e.buffer.version() != version {
                continue;
            }
            self.finished.insert(editor, key);
            if failures.is_empty() {
                self.failed.remove(&editor);
            } else {
                self.failed.insert(editor, failures);
            }
            let rope = e.buffer.rope().clone();
            if !self.hint_passes(&path).is_empty() {
                let inlays = hints
                    .into_iter()
                    .map(|(byte, label)| oxide_editor::Inlay {
                        at: rope.byte_to_char(byte.min(rope.len_bytes())),
                        label,
                        before_next: false,
                        pad_left: true,
                        pad_right: false,
                    })
                    .collect();
                self.hints.push((editor, inlays));
            }
            let pos = |byte: usize| {
                let (line, character) = e
                    .buffer
                    .utf16_position(rope.byte_to_char(byte.min(rope.len_bytes())));
                oxide_lsp::Position { line, character }
            };
            let mut fixes = Vec::new();
            let mut by_source = Vec::new();
            let before = self.sources.remove(&editor).unwrap_or_default();
            let mut now_sources = Vec::new();
            for (source, list) in found {
                let mut diags = Vec::new();
                for f in list {
                    let level = resolver.level_of_in(&f.id, &path).0;
                    diags.push(oxide_lsp::Diagnostic {
                        range: oxide_lsp::Range {
                            start: pos(f.range.start),
                            end: pos(f.range.end),
                        },
                        severity: level.lsp(),
                        message: f.message.clone(),
                        code: Some(f.id.clone()),
                        source: Some(source.to_string()),
                        data: None,
                        unnecessary: false,
                        deprecated: false,
                        href: None,
                        related: Vec::new(),
                    });
                    fixes.push(LocalFixes {
                        range: f.range,
                        id: f.id,
                        message: f.message,
                        fixes: f.fixes,
                    });
                }
                now_sources.push(source);
                by_source.push((source, diags));
            }
            for s in before {
                if !now_sources.contains(&s) {
                    by_source.push((s, Vec::new()));
                }
            }
            self.sources.insert(editor, now_sources);
            self.fixes.insert(editor, (version, fixes));
            out.push((editor, by_source));
        }
        out
    }

    /// Whether some local pass inspects `path`.
    pub fn inspects(&self, path: &Path) -> bool {
        self.contributions
            .iter()
            .any(|c| c.local.is_some() && c.applies(path))
    }

    /// Whether some local pass inspects `path` with an inspection
    /// `enabled` says is on. A pass's inspections are its own
    /// contribution's (its catalogue and defs), else those it says it
    /// `reports`, else those its source declares in another contribution
    /// (Anchor's `.rs` pass reports one of `Anchor.toml`'s ids). A source
    /// that declares none may report any, so it counts.
    pub fn inspects_with(&self, path: &Path, enabled: impl Fn(&str) -> bool) -> bool {
        self.contributions
            .iter()
            .filter(|c| c.applies(path))
            .filter_map(|c| c.local.as_ref().map(|(source, _)| (c, *source)))
            .any(|(c, source)| {
                let own: Vec<String> = c
                    .catalogue
                    .map(|f| f())
                    .unwrap_or_default()
                    .into_iter()
                    .chain(c.defs.iter().cloned())
                    .map(|d| d.id)
                    .collect();
                if !own.is_empty() {
                    return own.iter().any(|id| enabled(id));
                }
                if !c.reports.is_empty() {
                    return c.reports.iter().any(|id| enabled(id));
                }
                let ids: Vec<String> = self
                    .contributions
                    .iter()
                    .filter(|o| o.local.as_ref().is_some_and(|(s, _)| *s == source))
                    .flat_map(|o| {
                        o.catalogue
                            .map(|f| f())
                            .unwrap_or_default()
                            .into_iter()
                            .chain(o.defs.iter().cloned())
                    })
                    .map(|d| d.id)
                    .collect();
                ids.is_empty() || ids.iter().any(|id| enabled(id))
            })
    }

    /// Why checks of the editor's last finished run couldn't be done
    /// (none: they all ran).
    pub fn failures(&self, editor: WidgetId) -> &[(String, String)] {
        self.failed.get(&editor).map_or(&[], Vec::as_slice)
    }

    /// Whether `editor`'s text was too big to inspect: done, but nothing
    /// looked at it.
    pub fn too_big(&self, editor: WidgetId) -> bool {
        self.too_big.contains(&editor)
    }

    /// Whether `editor`'s last finished run is the one it wants now: for
    /// its text as it is, with the profiles it's inspected with now (an
    /// Inspect Code run's too), and nothing newer going or waiting.
    pub fn current(&self, tree: &mut WidgetTree, editor: WidgetId) -> bool {
        let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(editor) else {
            return true;
        };
        let version = e.buffer.version();
        match (self.finished.get(&editor), self.wanted.get(&editor)) {
            (Some(done), Some(wanted)) => {
                done == wanted && done.0 == version && !self.busy.contains(&editor)
            }
            _ => false,
        }
    }

    /// The fixes of the local problems at `byte` in `editor`'s text, if
    /// it's still the version inspected.
    pub fn at(&self, editor: WidgetId, version: u64, byte: usize) -> Vec<LocalFixes> {
        match self.fixes.get(&editor) {
            Some((v, all)) if *v == version => all
                .iter()
                .filter(|f| f.range.start <= byte && byte <= f.range.end)
                .cloned()
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Every local problem of an inspection in `editor`, for Fix All.
    pub fn all_of(&self, editor: WidgetId, version: u64, id: &str) -> Vec<LocalFixes> {
        match self.fixes.get(&editor) {
            Some((v, all)) if *v == version => all.iter().filter(|f| f.id == id).cloned().collect(),
            _ => Vec::new(),
        }
    }

    /// Inspect a text now, on this thread (Inspect Code's files no editor
    /// has open): what each source found.
    #[allow(dead_code)]
    pub fn inspect_text(
        &self,
        path: &Path,
        text: &str,
        root: &Path,
        resolver: &Resolver,
    ) -> Vec<(&'static str, Vec<Found>)> {
        let enabled = |id: &str| resolver.enabled_in(id, path);
        let req = LocalRequest {
            path,
            text,
            root,
            enabled: &enabled,
            wake: Arc::new(|| {}),
            failed: &|_, _| {},
        };
        self.passes(path)
            .iter()
            .map(|(source, run)| {
                let mut f = run(&req);
                f.retain(|x| resolver.enabled_in(&x.id, path));
                (*source, f)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// D-728: a pass that waited for a download, woken when it came,
    /// has its own file looked at again, not every open file; answers
    /// coming one after another make one more run.
    #[test]
    fn a_download_reinspects_only_its_file() {
        let runs: Arc<Mutex<HashMap<PathBuf, usize>>> = Arc::default();
        let woke = Arc::new(AtomicUsize::new(0));
        let (r, w) = (runs.clone(), woke.clone());
        let pass: crate::inspections::LocalInspect = Arc::new(move |req: &LocalRequest| {
            *r.lock().unwrap().entry(req.path.to_path_buf()).or_default() += 1;
            // a.txt's first run waits for three "downloads" that come.
            if req.path.ends_with("a.txt") && w.fetch_add(1, Ordering::SeqCst) == 0 {
                for _ in 0..3 {
                    (req.wake)();
                }
            }
            Vec::new()
        });
        let mut runner = LocalRunner {
            contributions: vec![InspectionContribution {
                extensions: vec!["txt"],
                local: Some(("Test", pass)),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        let docs: Vec<(WidgetId, PathBuf)> = ["a.txt", "b.txt"]
            .iter()
            .map(|n| {
                let p = PathBuf::from(format!("/nowhere/{n}"));
                let e = tree.add_child(
                    root,
                    oxide_editor::EditorView::new("x", Some(p.clone()), Box::new(|_| Vec::new())),
                );
                (e, p)
            })
            .collect();
        let resolver = std::rc::Rc::new(Resolver::default());
        let count = |n: &str| {
            runs.lock()
                .unwrap()
                .get(&PathBuf::from(format!("/nowhere/{n}")))
                .copied()
                .unwrap_or(0)
        };
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && count("a.txt") < 2 {
            runner.step(
                &mut tree,
                &docs,
                Path::new("/nowhere"),
                &resolver,
                None,
                None,
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        // A moment more: nothing else runs.
        let quiet = Instant::now() + REST * 2;
        while Instant::now() < quiet {
            runner.step(
                &mut tree,
                &docs,
                Path::new("/nowhere"),
                &resolver,
                None,
                None,
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(count("a.txt"), 2, "three answers, one more run");
        assert_eq!(count("b.txt"), 1, "the other file isn't looked at again");
    }

    /// An Inspect Code run with another profile inspects an open file
    /// again at once (it isn't held back as its own passes' ask is), and
    /// the file counts as done only once that run is in; a file waiting
    /// for a worker isn't done either.
    #[test]
    fn a_run_s_profile_inspects_again_and_is_waited_for() {
        let runs = Arc::new(AtomicUsize::new(0));
        let r = runs.clone();
        let pass: crate::inspections::LocalInspect = Arc::new(move |_: &LocalRequest| {
            r.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(30));
            Vec::new()
        });
        let mut runner = LocalRunner {
            contributions: vec![InspectionContribution {
                extensions: vec!["txt"],
                local: Some(("Test", pass)),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        let docs: Vec<(WidgetId, PathBuf)> = (0..MAX_WORKERS + 1)
            .map(|n| {
                let p = PathBuf::from(format!("/nowhere/{n}.txt"));
                let e = tree.add_child(
                    root,
                    oxide_editor::EditorView::new("x", Some(p.clone()), Box::new(|_| Vec::new())),
                );
                (e, p)
            })
            .collect();
        let resolver = std::rc::Rc::new(Resolver::default());
        let all_current = |runner: &LocalRunner, tree: &mut WidgetTree| {
            docs.iter().all(|(e, _)| runner.current(tree, *e))
        };
        let settle =
            |runner: &mut LocalRunner, tree: &mut WidgetTree, run: Option<RunProfile<'_>>| {
                let until = Instant::now() + Duration::from_secs(5);
                while Instant::now() < until {
                    runner.step(tree, &docs, Path::new("/nowhere"), &resolver, run, None);
                    if docs.iter().all(|(e, _)| runner.current(tree, *e)) {
                        return true;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
                false
            };
        assert!(settle(&mut runner, &mut tree, None));
        let first = runs.load(Ordering::SeqCst);
        assert_eq!(first, MAX_WORKERS + 1);
        // A run with its own profile over all of them: more files than
        // workers, so one waits; none is done until all ran again.
        let eds: HashMap<WidgetId, bool> = docs.iter().map(|(e, _)| (*e, false)).collect();
        let run_resolver = std::rc::Rc::new(Resolver::default());
        runner.step(
            &mut tree,
            &docs,
            Path::new("/nowhere"),
            &resolver,
            Some(RunProfile {
                editors: &eds,
                resolver: Some(&run_resolver),
                id: 7,
                only: None,
            }),
            None,
        );
        assert!(
            !all_current(&runner, &mut tree),
            "the waiting one isn't done"
        );
        assert!(settle(
            &mut runner,
            &mut tree,
            Some(RunProfile {
                editors: &eds,
                resolver: Some(&run_resolver),
                id: 7,
                only: None
            })
        ));
        assert_eq!(runs.load(Ordering::SeqCst), 2 * first);
    }

    /// A pass's inspections are its source's: declared by its own
    /// contribution or another of the same source (Anchor's `.rs` pass
    /// and `Anchor.toml`'s catalogue); one whose source declares none
    /// counts whatever is on.
    #[test]
    fn a_pass_s_inspections_are_its_source_s() {
        fn shared() -> Vec<crate::inspections::InspectionDef> {
            vec![
                crate::inspections::InspectionDef::new("x", "X", &["Test"]),
                crate::inspections::InspectionDef::new("y", "Y", &["Test"]),
            ]
        }
        let pass: crate::inspections::LocalInspect = Arc::new(|_: &LocalRequest| Vec::new());
        let runner = LocalRunner {
            contributions: vec![
                InspectionContribution {
                    names: vec!["Shared.toml"],
                    catalogue: Some(shared),
                    local: Some(("Shared", pass.clone())),
                    ..Default::default()
                },
                InspectionContribution {
                    extensions: vec!["rs"],
                    local: Some(("Shared", pass.clone())),
                    ..Default::default()
                },
                InspectionContribution {
                    extensions: vec!["md"],
                    local: Some(("Undeclared", pass.clone())),
                    ..Default::default()
                },
                // Reports only "y" of its source's.
                InspectionContribution {
                    extensions: vec!["ts"],
                    reports: vec!["y"],
                    local: Some(("Shared", pass)),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let rs = Path::new("/p/src/lib.rs");
        assert!(runner.inspects_with(rs, |id| id == "x"));
        assert!(!runner.inspects_with(rs, |_| false), "x is off");
        assert!(runner.inspects_with(Path::new("/p/a.md"), |_| false));
        assert!(!runner.inspects_with(Path::new("/p/a.txt"), |_| true));
        // A pass that says what it reports counts only for those: "x" on
        // alone (its source's, not its) doesn't make it inspect.
        let ts = Path::new("/p/a.ts");
        assert!(!runner.inspects_with(ts, |id| id == "x"));
        assert!(runner.inspects_with(ts, |id| id == "y"));
    }

    /// A run that asks for some inspections only (Code Cleanup's, Run
    /// Inspection by Name's) calls no other check in its own editors; an
    /// open file's on-the-fly checks are all still called.
    #[test]
    fn a_run_s_own_editors_ask_only_for_its_inspections() {
        let seen: Arc<Mutex<Vec<(PathBuf, bool, bool)>>> = Arc::default();
        let s = seen.clone();
        let pass: crate::inspections::LocalInspect = Arc::new(move |req: &LocalRequest| {
            if let Ok(mut s) = s.lock() {
                s.push((
                    req.path.to_path_buf(),
                    (req.enabled)("fix"),
                    (req.enabled)("other"),
                ));
            }
            Vec::new()
        });
        let mut runner = LocalRunner {
            contributions: vec![InspectionContribution {
                extensions: vec!["txt"],
                local: Some(("Test", pass)),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        let docs: Vec<(WidgetId, PathBuf)> = ["open", "own"]
            .iter()
            .map(|n| {
                let p = PathBuf::from(format!("/nowhere/{n}.txt"));
                let e = tree.add_child(
                    root,
                    oxide_editor::EditorView::new("x", Some(p.clone()), Box::new(|_| Vec::new())),
                );
                (e, p)
            })
            .collect();
        let resolver = std::rc::Rc::new(Resolver::default());
        let eds = HashMap::from([(docs[0].0, false), (docs[1].0, true)]);
        let only = Arc::new(HashSet::from(["fix".to_string()]));
        let run = RunProfile {
            editors: &eds,
            resolver: None,
            id: 3,
            only: Some(&only),
        };
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && !docs.iter().all(|(e, _)| runner.current(&mut tree, *e)) {
            runner.step(
                &mut tree,
                &docs,
                Path::new("/nowhere"),
                &resolver,
                Some(run),
                None,
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut seen = seen.lock().unwrap().clone();
        seen.sort();
        assert_eq!(
            seen,
            vec![
                (docs[0].1.clone(), true, true),
                (docs[1].1.clone(), true, false),
            ]
        );
    }

    /// A file's runs never overlap: texts typed while one runs wait for
    /// it, and then only the latest is inspected; what's shown is for it.
    #[test]
    fn a_file_has_one_run_at_a_time_and_the_latest_text_next() {
        let going = Arc::new(AtomicUsize::new(0));
        let most = Arc::new(AtomicUsize::new(0));
        let seen: Arc<Mutex<Vec<String>>> = Arc::default();
        let (g, m, sn) = (going.clone(), most.clone(), seen.clone());
        let pass: crate::inspections::LocalInspect = Arc::new(move |req: &LocalRequest| {
            let now = g.fetch_add(1, Ordering::SeqCst) + 1;
            m.fetch_max(now, Ordering::SeqCst);
            sn.lock().unwrap().push(req.text.to_string());
            std::thread::sleep(Duration::from_millis(150));
            g.fetch_sub(1, Ordering::SeqCst);
            vec![Found {
                range: 0..1,
                id: "t".into(),
                message: req.text.to_string(),
                fixes: Vec::new(),
            }]
        });
        let mut runner = LocalRunner {
            contributions: vec![InspectionContribution {
                extensions: vec!["txt"],
                local: Some(("Test", pass)),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        let p = PathBuf::from("/nowhere/a.txt");
        let e = tree.add_child(
            root,
            oxide_editor::EditorView::new("x", Some(p.clone()), Box::new(|_| Vec::new())),
        );
        let docs = vec![(e, p)];
        let resolver = std::rc::Rc::new(Resolver::default());
        let mut shown = Vec::new();
        let mut step = |tree: &mut WidgetTree, runner: &mut LocalRunner| {
            let (done, _) = runner.step(tree, &docs, Path::new("/nowhere"), &resolver, None, None);
            for (_, sources) in done {
                for (_, d) in sources {
                    shown.extend(d.into_iter().map(|d| d.message));
                }
            }
        };
        // The first look starts at once; then three edits, each resting.
        step(&mut tree, &mut runner);
        for c in ["a", "b", "c"] {
            tree.get_mut_quiet::<oxide_editor::EditorView>(e)
                .unwrap()
                .buffer
                .insert(c);
            let rest = Instant::now() + REST + Duration::from_millis(10);
            while Instant::now() < rest {
                step(&mut tree, &mut runner);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        let until = Instant::now() + Duration::from_secs(5);
        while Instant::now() < until && !runner.current(&mut tree, e) {
            step(&mut tree, &mut runner);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(runner.current(&mut tree, e));
        assert_eq!(most.load(Ordering::SeqCst), 1, "never two at once");
        let last = seen.lock().unwrap().last().cloned().unwrap();
        assert_eq!(last, "abcx", "the latest text");
        assert_eq!(shown.last().unwrap(), "abcx");
    }

    /// A rename keeps the editor and its text's version, but the file is
    /// another: it's inspected again, and renamed to one no pass takes,
    /// what was found goes.
    #[test]
    fn a_renamed_file_is_inspected_again() {
        let seen: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
        let sn = seen.clone();
        let pass: crate::inspections::LocalInspect = Arc::new(move |req: &LocalRequest| {
            sn.lock().unwrap().push(req.path.to_path_buf());
            vec![Found {
                range: 0..1,
                id: "t".into(),
                message: "m".into(),
                fixes: Vec::new(),
            }]
        });
        let mut runner = LocalRunner {
            contributions: vec![InspectionContribution {
                extensions: vec!["txt"],
                local: Some(("Test", pass)),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        let a = PathBuf::from("/nowhere/a.txt");
        let e = tree.add_child(
            root,
            oxide_editor::EditorView::new("x", Some(a.clone()), Box::new(|_| Vec::new())),
        );
        let resolver = std::rc::Rc::new(Resolver::default());
        let run = |tree: &mut WidgetTree, runner: &mut LocalRunner, p: &Path| {
            let docs = vec![(e, p.to_path_buf())];
            let mut shown = Vec::new();
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                let (done, _) =
                    runner.step(tree, &docs, Path::new("/nowhere"), &resolver, None, None);
                shown.extend(done);
                let done = !runner.inspects(p) || runner.current(tree, e);
                if done && !shown.is_empty() || Instant::now() > until {
                    return shown;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        run(&mut tree, &mut runner, &a);
        let b = PathBuf::from("/nowhere/b.txt");
        run(&mut tree, &mut runner, &b);
        assert_eq!(*seen.lock().unwrap(), [a, b]);
        let gone = run(&mut tree, &mut runner, Path::new("/nowhere/c.md"));
        assert_eq!(gone.len(), 1);
        assert!(gone[0].1.iter().all(|(_, d)| d.is_empty()), "cleared");
    }

    /// A check that couldn't be done is kept with the editor's run, so
    /// Inspect Code doesn't count the file as clean; a later run that
    /// works clears it.
    #[test]
    fn a_failed_check_is_kept_with_its_run() {
        let fail = Arc::new(std::sync::atomic::AtomicBool::new(true));
        let f = fail.clone();
        let pass: crate::inspections::LocalInspect = Arc::new(move |req: &LocalRequest| {
            if f.load(Ordering::SeqCst) {
                (req.failed)("plugin.p.t", "plugin.p.t: trapped".into());
            }
            Vec::new()
        });
        let mut runner = LocalRunner {
            contributions: vec![InspectionContribution {
                extensions: vec!["txt"],
                local: Some(("Test", pass)),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        let a = PathBuf::from("/nowhere/a.txt");
        let e = tree.add_child(
            root,
            oxide_editor::EditorView::new("x", Some(a.clone()), Box::new(|_| Vec::new())),
        );
        let resolver = std::rc::Rc::new(Resolver::default());
        let docs = vec![(e, a.clone())];
        let settle = |tree: &mut WidgetTree, runner: &mut LocalRunner| {
            let until = Instant::now() + Duration::from_secs(5);
            loop {
                runner.step(tree, &docs, Path::new("/nowhere"), &resolver, None, None);
                if runner.current(tree, e) || Instant::now() > until {
                    return;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        settle(&mut tree, &mut runner);
        assert_eq!(
            runner.failures(e),
            [("plugin.p.t".to_string(), "plugin.p.t: trapped".to_string())]
        );
        fail.store(false, Ordering::SeqCst);
        runner.again();
        settle(&mut tree, &mut runner);
        assert!(runner.failures(e).is_empty());
        // Failed again, then renamed to what nothing inspects: no run, and
        // no failure kept for it.
        fail.store(true, Ordering::SeqCst);
        runner.again();
        settle(&mut tree, &mut runner);
        assert!(!runner.failures(e).is_empty());
        let renamed = vec![(e, PathBuf::from("/nowhere/a.bin"))];
        runner.step(
            &mut tree,
            &renamed,
            Path::new("/nowhere"),
            &resolver,
            None,
            None,
        );
        assert!(runner.failures(e).is_empty());
    }

    /// A run for the path a file had before a rename, finishing after it,
    /// isn't shown for the new path; the new path's run is.
    #[test]
    fn a_run_for_the_old_path_is_dropped() {
        let open = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let gate = open.clone();
        let pass: crate::inspections::LocalInspect = Arc::new(move |req: &LocalRequest| {
            while !gate.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(1));
            }
            vec![Found {
                range: 0..1,
                id: "t".into(),
                message: req.path.display().to_string(),
                fixes: Vec::new(),
            }]
        });
        let mut runner = LocalRunner {
            contributions: vec![InspectionContribution {
                extensions: vec!["txt"],
                local: Some(("Test", pass)),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        let (a, b) = (
            PathBuf::from("/nowhere/a.txt"),
            PathBuf::from("/nowhere/b.txt"),
        );
        let e = tree.add_child(
            root,
            oxide_editor::EditorView::new("x", Some(a.clone()), Box::new(|_| Vec::new())),
        );
        let resolver = std::rc::Rc::new(Resolver::default());
        let mut step = |tree: &mut WidgetTree, p: &Path| {
            let docs = vec![(e, p.to_path_buf())];
            runner
                .step(tree, &docs, Path::new("/nowhere"), &resolver, None, None)
                .0
        };
        // Asked for a.txt; renamed to b.txt while it runs.
        assert!(step(&mut tree, &a).is_empty());
        assert!(step(&mut tree, &b).is_empty());
        open.store(true, Ordering::SeqCst);
        let until = Instant::now() + Duration::from_secs(5);
        let shown = loop {
            let shown = step(&mut tree, &b);
            if !shown.is_empty() || Instant::now() > until {
                break shown;
            }
            std::thread::sleep(Duration::from_millis(5));
        };
        let messages: Vec<&str> = shown
            .iter()
            .flat_map(|(_, s)| {
                s.iter()
                    .flat_map(|(_, d)| d.iter().map(|d| d.message.as_str()))
            })
            .collect();
        assert_eq!(messages, ["/nowhere/b.txt"]);
    }
}
