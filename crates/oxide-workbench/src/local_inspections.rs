//! Inspections OxIDE runs itself (D-710): each open file whose
//! contributions have a local pass ([`InspectionContribution::local`]) is
//! inspected on a worker once its text has rested a moment, and again when
//! the profile changes or a contributor asks (a download came, a word was
//! saved). What's found joins the file's other problems
//! (`Analysis::set_local`), and its fixes are kept for ⌥⏎ while the text
//! is the one inspected.

use std::collections::HashMap;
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

/// A finished run: the editor, the text version and generation it was for,
/// the file, and what each source found.
type Done = (
    WidgetId,
    u64,
    u64,
    Vec<(&'static str, Vec<Found>)>,
    Vec<(usize, String)>,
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
    /// Per editor: the version and generation last asked, and since when
    /// it's been waiting to rest.
    asked: HashMap<WidgetId, (u64, u64)>,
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
    /// show; `Some(deadline)` when a file is still resting.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        tree: &mut WidgetTree,
        docs: &[(WidgetId, PathBuf)],
        root: &Path,
        resolver: &std::rc::Rc<Resolver>,
        waker: Option<&oxide_ui::Waker>,
    ) -> (Vec<Shown>, Option<Instant>) {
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
            return (Vec::new(), None);
        }
        let now = Instant::now();
        for (editor, path) in docs {
            let passes = self.passes(path);
            let hint_passes = self.hint_passes(path);
            if passes.is_empty() && hint_passes.is_empty() {
                continue;
            }
            let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(*editor) else {
                continue;
            };
            let version = e.buffer.version();
            if self.asked.get(editor) == Some(&(version, generation)) {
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
                self.asked.insert(*editor, (version, generation));
                continue;
            }
            self.asked.insert(*editor, (version, generation));
            let text = e.buffer.text();
            let tx = self.tx.clone();
            let (editor, path, root) = (*editor, path.clone(), root.to_path_buf());
            let resolver = Resolver::clone(resolver);
            let again = self.again_handle();
            let waker = waker.cloned();
            std::thread::Builder::new()
                .name("local-inspections".into())
                .spawn(move || {
                    let enabled = |id: &str| resolver.enabled(id);
                    let req = LocalRequest {
                        path: &path,
                        text: &text,
                        root: &root,
                        enabled: &enabled,
                        wake: again,
                    };
                    let found = passes
                        .iter()
                        .map(|(source, run)| {
                            let mut f = run(&req);
                            f.retain(|x| resolver.enabled(&x.id));
                            (*source, f)
                        })
                        .collect();
                    let hints = hint_passes.iter().flat_map(|h| h(&req)).collect();
                    let _ = tx.send((editor, version, generation, found, hints));
                    if let Some(w) = waker {
                        w.wake();
                    }
                })
                .ok();
        }
        // Closed editors forgotten.
        self.asked.retain(|e, _| docs.iter().any(|(d, _)| d == e));
        self.resting.retain(|e, _| docs.iter().any(|(d, _)| d == e));
        self.fixes.retain(|e, _| docs.iter().any(|(d, _)| d == e));
        let mut out = Vec::new();
        while let Ok((editor, version, _, found, hints)) = self.rx.try_recv() {
            let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(editor) else {
                continue;
            };
            if e.buffer.version() != version {
                continue;
            }
            let rope = e.buffer.rope().clone();
            if !self
                .hint_passes(
                    &docs
                        .iter()
                        .find(|(d, _)| *d == editor)
                        .map(|(_, p)| p.clone())
                        .unwrap_or_default(),
                )
                .is_empty()
            {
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
                    let level = resolver.level_of(&f.id).0;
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
        (out, due)
    }

    /// Whether some local pass inspects `path`.
    pub fn inspects(&self, path: &Path) -> bool {
        self.contributions
            .iter()
            .any(|c| c.local.is_some() && c.applies(path))
    }

    /// Whether `editor`'s last run is for its text as it is now.
    pub fn current(&self, tree: &mut WidgetTree, editor: WidgetId) -> bool {
        let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(editor) else {
            return true;
        };
        self.fixes
            .get(&editor)
            .is_some_and(|(v, _)| *v == e.buffer.version())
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
        let enabled = |id: &str| resolver.enabled(id);
        let req = LocalRequest {
            path,
            text,
            root,
            enabled: &enabled,
            wake: Arc::new(|| {}),
        };
        self.passes(path)
            .iter()
            .map(|(source, run)| {
                let mut f = run(&req);
                f.retain(|x| resolver.enabled(&x.id));
                (*source, f)
            })
            .collect()
    }
}
