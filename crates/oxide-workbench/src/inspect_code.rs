//! Inspect Code, Run Inspection by Name and Code Cleanup (D-712, D-713),
//! IntelliJ's:
//!
//! - **The scope dialog** ("Specify Inspection Scope", "Specify Code
//!   Cleanup Scope"): the whole project, uncommitted files, the current
//!   file or its directory; test sources or not; the inspection profile.
//! - **A run:** the scope's files found off the UI thread (the project's
//!   files its languages inspect, `excluded` folders left out), and the
//!   texts of those no editor has open read there too; they're opened in
//!   hidden editors for their servers, as commit checks do (D-652), a few
//!   each frame (D-718). Once the servers have loaded and gone idle
//!   after being told the files are saved (a check-on-save linter runs
//!   then), the files' problems are asked for again, and taken.
//! - **Inspect Code** shows what the profile keeps in the Problems
//!   window's **Inspection Results** tab, by inspection (D-712).
//!   **Run Inspection by Name** first picks one inspection: only its
//!   problems are kept.
//! - **Code Cleanup** applies, file by file, the fixes of the problems
//!   whose inspection is a cleanup one and on in the profile (Fix All's
//!   choice per problem, D-710); hidden editors' files are saved after
//!   (D-713). **Silent Code Cleanup** does the current file with the
//!   current profile, without asking.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_lsp::Diagnostic;
use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label, picker, toggle};
use oxide_ui::kit::widgets::{Dialog, Panel};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::vstack;

use crate::inspections::{Level, Resolver, Store};
use crate::{Workbench, inspect, workspace_edit};

/// How long a server may take to load before the run goes on without it.
const SERVER_WAIT: Duration = Duration::from_secs(90);
/// How long a run waits for OxIDE's own inspections of its files (queued
/// a few at a time) before reporting without them.
const LOCAL_WAIT: Duration = Duration::from_secs(600);
/// How long a server has to start the check a save asks for.
const CHECK_START: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 3000 });
/// How long the servers stay idle before their problems are taken.
const IDLE: Duration = Duration::from_millis(if cfg!(test) { 20 } else { 1000 });
/// How long a new hidden editor waits to be taken up by a server.
const OPEN_WAIT: Duration = Duration::from_millis(if cfg!(test) { 50 } else { 2000 });
/// At most this many files are opened in hidden editors; the rest get
/// what a check on saving reports (and OxIDE's own inspections).
const MAX_OPENED: usize = 1000;
/// How long Code Cleanup waits for one file's server fixes.
const FIX_WAIT: Duration = Duration::from_secs(10);
/// How many rounds of fixes Code Cleanup gives one file (each round's
/// fixes may leave new problems; D-719).
const MAX_ROUNDS: usize = 8;

/// What a run covers.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum InspectScope {
    Project,
    Uncommitted,
    File(PathBuf),
    Directory(PathBuf),
    /// Files given (Actions on Save's changed ones).
    Files(Vec<PathBuf>),
    /// A named scope's files (D-737: the scopes D-735 added).
    Named(crate::scopes::Matcher),
    /// Files and folders chosen in the Project view (D-739): the
    /// folders' files found with the run's, leaving out excluded and
    /// ignored ones, and tests unless they're included.
    Selection(Vec<PathBuf>),
}

impl InspectScope {
    /// As the results' title names it.
    pub fn title(&self, root: &Path) -> String {
        let name = |p: &Path| p.strip_prefix(root).unwrap_or(p).display().to_string();
        match self {
            InspectScope::Project => format!(
                "Project '{}'",
                root.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            ),
            InspectScope::Uncommitted => "Uncommitted Files".into(),
            InspectScope::File(p) => format!("File '{}'", name(p)),
            InspectScope::Directory(p) => format!("Directory '{}'", name(p)),
            InspectScope::Files(f) => format!("{} files", f.len()),
            InspectScope::Named(m) => format!("Scope '{}'", m.name),
            InspectScope::Selection(p) => format!("{} selected files and folders", p.len()),
        }
    }
}

/// A run asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct InspectRequest {
    pub scope: InspectScope,
    pub tests: bool,
    /// The profile's name.
    pub profile: String,
    /// Run Inspection by Name's one inspection.
    pub only: Option<String>,
    /// Code Cleanup rather than Inspect Code.
    pub cleanup: bool,
    /// Actions on Save's cleanup: these editors, then saving (reformat,
    /// optimize imports).
    pub then_save: Option<(bool, bool)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Collecting,
    Opening,
    Analyzing,
    Cleaning,
}

/// A scope's files, found on a worker, with the texts of those to open
/// in hidden editors (read there too, D-718).
type FoundFiles = (Vec<PathBuf>, Vec<(PathBuf, String, oxide_text::FileFormat)>);

/// How long a frame may spend opening hidden editors (D-718).
const OPEN_BUDGET: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 4 });

/// A run under way.
pub(crate) struct InspectRun {
    pub req: InspectRequest,
    stage: Stage,
    found: Option<Receiver<FoundFiles>>,
    /// Texts read, still to open in hidden editors.
    to_open: VecDeque<(PathBuf, String, oxide_text::FileFormat)>,
    files: Vec<PathBuf>,
    /// The editors of the files opened (theirs or hidden).
    editors: Vec<(WidgetId, PathBuf)>,
    hidden: Vec<WidgetId>,
    /// `editors`, each with whether it's in `hidden`: kept as they're
    /// opened, not worked out each frame, and looked up by id (every open
    /// file is, each frame).
    editor_own: HashMap<WidgetId, bool>,
    /// The inspections asked for in its own editors, when not all: Code
    /// Cleanup's, or Run Inspection by Name's one.
    pub only_ids: Option<Arc<HashSet<String>>>,
    /// Its profile, when it isn't the window's: OxIDE's own passes run
    /// with it too in the run's files, so what it turns on is found.
    pub resolver: Option<std::rc::Rc<Resolver>>,
    /// Which run and profile `resolver` is: new for each run, and again
    /// when the settings change while it waits.
    pub resolver_id: u64,
    /// Reported before OxIDE's own inspections of every file finished.
    incomplete: bool,
    /// Reported before every language server had answered for its files
    /// (`SERVER_WAIT`, or `FIX_WAIT` after a cleanup's fix): what they'd
    /// still have found isn't in it.
    servers_late: bool,
    /// The frame at `LOCAL_WAIT`'s deadline was asked for (once a run).
    local_deadline: bool,
    /// Files OxIDE's own inspections never looked at: past the hidden
    /// editors' limit ([`MAX_OPENED`]), unreadable, or too big.
    skipped: usize,
    /// Files whose own checks failed (a plugin's call), and the first
    /// reason: not counted as clean.
    failed: Option<(usize, String)>,
    host: Option<WidgetId>,
    since: Instant,
    saved_at: Option<Instant>,
    idle_since: Option<Instant>,
    repulled: bool,
    /// Code Cleanup: the editors left, the one waiting for its server's
    /// fixes and since when, and how many problems were fixed.
    queue: VecDeque<WidgetId>,
    pub waiting: Option<(WidgetId, Instant)>,
    fixed: usize,
    /// An editor whose text a fix just changed: its problems are looked
    /// at again once they're for the new text (D-719), and how many
    /// rounds each editor has had (at most [`MAX_ROUNDS`]).
    stale: Option<(WidgetId, Instant)>,
    rounds: std::collections::HashMap<WidgetId, usize>,
    /// The editor whose big text's suppression comments a worker is
    /// finding before its fixes (D-715), and since when.
    suppress_wait: Option<(WidgetId, Instant, u64)>,
    /// Code Cleanup left a file because its suppression comments weren't
    /// found in time.
    suppress_skipped: bool,
    /// The deadline a frame was asked for, for the suppression wait.
    suppress_deadline: Option<Instant>,
}

/// A new id for a run's profile (never 0, which is no run).
fn next_run_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl InspectRun {
    /// The editors of its files, each with whether it's the run's own
    /// (hidden, opened for it).
    pub(crate) fn editor_ids(&self) -> &HashMap<WidgetId, bool> {
        &self.editor_own
    }

    /// The editor of one of its files, the run's own (hidden) or not.
    fn add_editor(&mut self, editor: WidgetId, path: PathBuf, own: bool) {
        if own {
            self.hidden.push(editor);
        }
        self.editors.push((editor, path));
        self.editor_own.insert(editor, own);
    }
}

/// Whether a path is a test's (Inspect Code's "Include test sources" off
/// leaves them out): under a `tests`, `test`, `benches` or `__tests__`
/// folder, or named as tests are (`*_test.*`, `test_*.*`, `*.test.*`,
/// `*.spec.*`).
pub fn is_test_path(rel: &Path) -> bool {
    let folders = rel
        .parent()
        .into_iter()
        .flat_map(|p| p.components())
        .any(|c| {
            matches!(
                c.as_os_str().to_str(),
                Some("tests" | "test" | "benches" | "__tests__")
            )
        });
    let name = rel.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let stem = name.split('.').next().unwrap_or_default();
    folders
        || stem.ends_with("_test")
        || stem.starts_with("test_")
        || name.contains(".test.")
        || name.contains(".spec.")
}

/// The scope's files (absolute), found off the UI thread: those `wanted`
/// keeps (a language inspects them). `uncommitted`: the version control's
/// changed files (the workbench's `Git::status`), for Uncommitted Files.
pub fn scope_files(
    root: &Path,
    excluded: &[String],
    scope: &InspectScope,
    tests: bool,
    uncommitted: &[PathBuf],
    wanted: &dyn Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = match scope {
        InspectScope::Project => oxide_index::walk(root, excluded)
            .into_iter()
            .map(|r| root.join(r))
            .collect(),
        InspectScope::Directory(d) => oxide_index::walk_in(root, d, excluded)
            .into_iter()
            .map(|r| d.join(r))
            .collect(),
        InspectScope::File(f) => vec![f.clone()],
        InspectScope::Files(f) => f.clone(),
        InspectScope::Selection(paths) => paths
            .iter()
            .flat_map(|p| {
                if p.is_dir() {
                    oxide_index::walk_in(root, p, excluded)
                        .into_iter()
                        .map(|r| p.join(r))
                        .collect()
                } else {
                    vec![p.clone()]
                }
            })
            .collect(),
        InspectScope::Named(m) => oxide_index::walk(root, excluded)
            .into_iter()
            .filter(|r| m.matches(&r.replace('\\', "/")))
            .map(|r| root.join(r))
            .collect(),
        // The version control's changed files, as it read them (D-759):
        // never read here, past `Git::hold` (Safe Mode).
        InspectScope::Uncommitted => uncommitted.to_vec(),
    };
    files.retain(|p| {
        p.is_file()
            && wanted(p)
            && (tests
                || matches!(scope, InspectScope::File(_) | InspectScope::Files(_))
                || !is_test_path(p.strip_prefix(root).unwrap_or(p)))
    });
    files.sort();
    files.dedup();
    files
}

// ── The scope dialog ────────────────────────────────────────────────────

#[derive(Default)]
struct Handles {
    scope: Option<State<String>>,
    tests: Option<State<bool>>,
    profile: Option<State<String>>,
}

#[derive(Clone)]
struct Form {
    scopes: Vec<(String, String)>,
    profiles: Vec<String>,
    current: String,
    initial_scope: String,
    initial_tests: bool,
    handles: Rc<RefCell<Handles>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.handles, &o.handles)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let scope = cx.state(|| self.initial_scope.clone());
        let tests = cx.state(|| self.initial_tests);
        let profile = cx.state(|| self.current.clone());
        {
            let mut h = self.handles.borrow_mut();
            h.scope = Some(scope);
            h.tests = Some(tests);
            h.profile = Some(profile);
        }
        let profiles = self
            .profiles
            .iter()
            .map(|p| (p.clone(), p.clone()))
            .collect();
        vstack![
            label("Inspection scope").size(12.0).secondary(),
            picker(self.scopes.clone(), scope),
            toggle("Include test sources", tests),
            label("Inspection profile").size(12.0).secondary(),
            picker(profiles, profile),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(400.0), None)
    }
}

/// The open scope dialog: what it's for (`only`, `cleanup`) and its form.
pub(crate) struct ScopeDialog {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    handles: Rc<RefCell<Handles>>,
    scopes: Vec<(String, InspectScope)>,
    only: Option<String>,
    cleanup: bool,
}

impl ScopeDialog {
    /// The scopes offered, in order (tests).
    #[cfg(test)]
    pub fn scopes_for_tests(&self) -> Vec<InspectScope> {
        self.scopes.iter().map(|(_, s)| s.clone()).collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn show(
        tree: &mut WidgetTree,
        root: &Path,
        active: Option<&Path>,
        store: &Store,
        only: Option<(String, String)>,
        cleanup: bool,
        last: Option<&InspectRequest>,
        preset: Option<InspectScope>,
        named: Vec<crate::scopes::Matcher>,
        vcs: bool,
    ) -> Self {
        let mut scopes: Vec<(String, InspectScope)> = Vec::new();
        // The Project view's file or folder (D-737), first and chosen.
        if let Some(p) = &preset {
            scopes.push(("selection".into(), p.clone()));
        }
        scopes.push(("project".into(), InspectScope::Project));
        // Only with version control on: not in Safe Mode, where no
        // repository is read (D-759).
        if vcs {
            scopes.push(("uncommitted".into(), InspectScope::Uncommitted));
        }
        if let Some(f) = active {
            scopes.push(("file".into(), InspectScope::File(f.to_path_buf())));
            if let Some(d) = f.parent().filter(|d| d.starts_with(root)) {
                scopes.push(("directory".into(), InspectScope::Directory(d.to_path_buf())));
            }
        }
        // The named scopes (D-737).
        for m in named {
            scopes.push((format!("scope:{}", m.name), InspectScope::Named(m)));
        }
        let initial = if preset.is_some() {
            "selection".to_string()
        } else {
            last.and_then(|l| scopes.iter().find(|(_, s)| *s == l.scope))
                .map(|(k, _)| k.clone())
                .or_else(|| active.map(|_| "file".to_string()))
                .unwrap_or_else(|| "project".into())
        };
        let handles: Rc<RefCell<Handles>> = Rc::default();
        let form = Form {
            scopes: scopes
                .iter()
                .map(|(k, s)| {
                    let title = match s {
                        InspectScope::Project => "Whole project".to_string(),
                        InspectScope::Uncommitted => "Uncommitted files".to_string(),
                        s => s.title(root),
                    };
                    (k.clone(), title)
                })
                .collect(),
            profiles: store.names(),
            current: last.map_or_else(|| store.current.clone(), |l| l.profile.clone()),
            initial_scope: initial,
            initial_tests: last.is_none_or(|l| l.tests),
            handles: handles.clone(),
        };
        let title = match (&only, cleanup) {
            (_, true) => "Specify Code Cleanup Scope".to_string(),
            (Some((_, t)), _) => format!("Run '{t}'"),
            _ => "Specify Inspection Scope".to_string(),
        };
        let button = if cleanup { "Run" } else { "Analyze" };
        let (overlay, choice) = Dialog::show_with(
            tree,
            &title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, form);
            })),
            &[button, "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            handles,
            scopes,
            only: only.map(|(id, _)| id),
            cleanup,
        }
    }

    /// Each frame: the run asked for once chosen (`Some(None)`:
    /// cancelled).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<InspectRequest>> {
        let c = self.choice.take()?;
        tree.close_overlay(self.overlay);
        if c != 0 {
            return Some(None);
        }
        Some(Some(self.answer()))
    }

    fn answer(&self) -> InspectRequest {
        let h = self.handles.borrow();
        let key = h.scope.map(|s| s.get()).unwrap_or_default();
        let scope = self
            .scopes
            .iter()
            .find(|(k, _)| *k == key)
            .map_or(InspectScope::Project, |(_, s)| s.clone());
        InspectRequest {
            scope,
            tests: h.tests.is_none_or(|t| t.get()),
            profile: h.profile.map(|p| p.get()).unwrap_or_default(),
            only: self.only.clone(),
            cleanup: self.cleanup,
            then_save: None,
        }
    }

    /// Choose a scope and press the button (tests).
    #[cfg(test)]
    pub fn answer_for_tests(&self, scope: &str, tests: bool) {
        let h = self.handles.borrow();
        if let Some(s) = h.scope {
            s.set(scope.to_string());
        }
        if let Some(t) = h.tests {
            t.set(tests);
        }
        self.choice.set(Some(0));
    }
}

// ── Runs ────────────────────────────────────────────────────────────────

impl Workbench {
    /// Inspect Code… or Code Cleanup… (D-712, D-713): the scope dialog.
    pub(crate) fn show_inspect_dialog(
        &mut self,
        tree: &mut WidgetTree,
        only: Option<(String, String)>,
        cleanup: bool,
        preset: Option<InspectScope>,
    ) {
        // Asked again while one runs: that one stops.
        if self.inspect_run.is_some() {
            self.stop_inspection(tree);
            self.notice = Some("Inspection stopped".into());
            return;
        }
        let store = Store::from_settings(&self.settings);
        let active = self.editors.active().map(|d| d.path.clone());
        let facts = self.scope_facts(tree);
        let named: Vec<crate::scopes::Matcher> = self
            .pv
            .scopes
            .names()
            .iter()
            .filter_map(|n| crate::scopes::Matcher::named(n, facts.clone()))
            .collect();
        self.inspect_dialog = Some(ScopeDialog::show(
            tree,
            &self.root_dir,
            active.as_deref(),
            &store,
            only,
            cleanup,
            self.last_inspect.as_ref(),
            preset,
            named,
            self.git.vcs().is_some(),
        ));
    }

    /// Run Inspection by Name (⌥⇧⌘I): every inspection, searchable; the
    /// one chosen goes to the scope dialog.
    pub(crate) fn show_inspection_by_name(&mut self, tree: &mut WidgetTree) {
        let resolver = self.analysis.resolver.clone();
        let items: Vec<(String, String, String)> = resolver
            .catalogue()
            .into_iter()
            .map(|d| (d.id.clone(), d.title.clone(), d.group.join(" ▸ ")))
            .collect();
        if items.is_empty() {
            self.notice = Some("No inspections".into());
            return;
        }
        let rows = items
            .iter()
            .map(|(_, t, g)| oxide_ui::kit::widgets::PopupItem {
                label: t.clone(),
                detail: g.clone(),
                ..Default::default()
            })
            .collect();
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let c = chosen.clone();
        let anchor = {
            let f = tree.frame(self.editors.container);
            oxide_render::Rect::new(f.x + f.w / 2.0 - 260.0, f.y + 60.0, 1.0, 1.0)
        };
        let popup = tree.show_overlay(
            oxide_ui::kit::widgets::Popup::default(),
            anchor,
            oxide_ui::kit::OverlayOptions {
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let mut list = oxide_ui::kit::widgets::PopupList::new(rows, 0)
            .filterable()
            .ui_font()
            .max_rows(16)
            .max_width(620.0)
            .on_accept(move |_, i| c.set(Some(i)));
        list.overlay = Some(popup);
        let field = tree.add_child(
            popup,
            oxide_ui::kit::widgets::SearchField::new("Enter inspection name").small(),
        );
        let list = tree.add_child(popup, list);
        tree.set_focus(Some(field));
        self.inspection_picker = Some((popup, field, list, chosen, items));
    }

    /// Run Inspection by Name's popup: the field filters the list, the
    /// choice opens the scope dialog.
    pub(crate) fn run_inspection_picker(&mut self, tree: &mut WidgetTree) {
        let Some((popup, field, list, chosen, items)) = self.inspection_picker.take() else {
            return;
        };
        if let Some(i) = chosen.take() {
            tree.close_overlay(popup);
            if let Some((id, title, _)) = items.get(i) {
                self.show_inspect_dialog(tree, Some((id.clone(), title.clone())), false, None);
            }
            return;
        }
        if !tree.is_overlay(popup) {
            return;
        }
        let query = tree
            .get_mut_quiet::<oxide_ui::kit::widgets::SearchField>(field)
            .map(|f| f.text().to_string())
            .unwrap_or_default();
        if let Some(l) = tree.get_mut_quiet::<oxide_ui::kit::widgets::PopupList>(list)
            && l.query() != query
        {
            l.set_query(query);
            let f = tree.frame(list);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
        self.inspection_picker = Some((popup, field, list, chosen, items));
    }

    /// The scope dialog's answer: the run started.
    pub(crate) fn run_inspect_dialog(&mut self, tree: &mut WidgetTree) {
        let Some(d) = &mut self.inspect_dialog else {
            return;
        };
        let Some(answer) = d.sync(tree) else {
            return;
        };
        self.inspect_dialog = None;
        if let Some(req) = answer {
            self.start_inspection(tree, req);
        }
    }

    /// Start a run: its files found on a worker.
    pub(crate) fn start_inspection(&mut self, tree: &mut WidgetTree, req: InspectRequest) {
        if !req.cleanup || req.then_save.is_none() {
            self.last_inspect = Some(req.clone());
        }
        let (tx, rx) = channel();
        let root = self.root_dir.clone();
        let excluded = self.excluded.clone();
        let scope = req.scope.clone();
        let tests = req.tests;
        let wanted = self.inspected_kinds();
        let waker = self.waker.clone();
        let uncommitted: Vec<PathBuf> = if scope == InspectScope::Uncommitted {
            self.git
                .status
                .iter()
                .filter(|(_, k)| **k != oxide_vcs::StatusKind::Deleted)
                .map(|(p, _)| p.clone())
                .collect()
        } else {
            Vec::new()
        };
        let open: Vec<PathBuf> = self.all_docs().into_iter().map(|(_, p)| p).collect();
        let work = move || {
            let files = scope_files(&root, &excluded, &scope, tests, &uncommitted, &|p| {
                wanted(p)
            });
            // The texts of those no editor has open, read here, not on
            // the UI thread (D-718).
            let read = files
                .iter()
                .filter(|p| !open.contains(p))
                .take(MAX_OPENED)
                .filter_map(|p| {
                    let (text, format) = oxide_text::read_text(p).ok()?;
                    Some((p.clone(), text, format))
                })
                .collect();
            let _ = tx.send((files, read));
            if let Some(w) = waker {
                w.wake();
            }
        };
        if self.waker.is_some() {
            std::thread::spawn(work);
        } else {
            work();
        }
        let what = if req.cleanup {
            "Code Cleanup"
        } else {
            "Inspecting code"
        };
        self.inspect_status = Some(format!("{what}: finding files…"));
        let resolver = self.own_run_resolver(&req);
        let only_ids = self.run_only_ids(&req);
        self.inspect_run = Some(InspectRun {
            req,
            stage: Stage::Collecting,
            found: Some(rx),
            to_open: VecDeque::new(),
            files: Vec::new(),
            editors: Vec::new(),
            hidden: Vec::new(),
            editor_own: HashMap::new(),
            only_ids,
            resolver,
            resolver_id: next_run_id(),
            incomplete: false,
            servers_late: false,
            local_deadline: false,
            skipped: 0,
            failed: None,
            host: None,
            since: Instant::now(),
            saved_at: None,
            idle_since: None,
            repulled: false,
            queue: VecDeque::new(),
            waiting: None,
            fixed: 0,
            stale: None,
            rounds: Default::default(),
            suppress_wait: None,
            suppress_skipped: false,
            suppress_deadline: None,
        });
        self.wake_inspection_later(tree);
    }

    /// Which files a run takes: those a language server or OxIDE's own
    /// inspections look at.
    fn inspected_kinds(&self) -> impl Fn(&Path) -> bool + Send + 'static {
        let exts = self.analysis.served_extensions();
        let locals = self.local_runner.contributions.clone();
        move |p: &Path| {
            let ext = p.extension().and_then(|e| e.to_str()).unwrap_or_default();
            exts.iter().any(|e| e == ext)
                || locals.iter().any(|c| c.local.is_some() && c.applies(p))
        }
    }

    /// Editors the local inspections also run in: the run's hidden ones.
    pub(crate) fn inspection_docs(&self) -> Vec<(WidgetId, PathBuf)> {
        self.inspect_run
            .as_ref()
            .map(|r| {
                r.editors
                    .iter()
                    .filter(|(e, _)| r.editor_own.get(e) == Some(&true))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    }

    /// One frame asked for at a Code Cleanup suppression wait's deadline
    /// (once a wait: timers aren't replaced).
    fn arm_suppress_deadline(&self, tree: &mut WidgetTree, run: &mut InspectRun, since: Instant) {
        let at = since + FIX_WAIT;
        if run.suppress_deadline != Some(at) {
            run.suppress_deadline = Some(at);
            tree.invalidate_at(oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0), at);
        }
    }

    fn wake_inspection_later(&self, tree: &mut WidgetTree) {
        tree.invalidate_at(
            oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0),
            Instant::now() + Duration::from_millis(250),
        );
    }

    /// Stop the run (the status bar's ×, or a new project): hidden
    /// editors closed.
    pub(crate) fn stop_inspection(&mut self, tree: &mut WidgetTree) {
        if let Some(run) = self.inspect_run.take() {
            for e in run.hidden {
                tree.remove(e);
            }
            if let Some(h) = run.host {
                tree.remove(h);
            }
        }
        self.inspect_status = None;
    }

    /// Each frame and wake: the run moved on as far as it can.
    pub(crate) fn run_inspection(&mut self, tree: &mut WidgetTree) {
        self.run_inspection_picker(tree);
        self.run_inspect_dialog(tree);
        let Some(mut run) = self.inspect_run.take() else {
            return;
        };
        let keep = self.step_inspection(tree, &mut run);
        if keep {
            self.inspect_run = Some(run);
        } else {
            for e in std::mem::take(&mut run.hidden) {
                tree.remove(e);
            }
            if let Some(h) = run.host.take() {
                tree.remove(h);
            }
        }
    }

    fn step_inspection(&mut self, tree: &mut WidgetTree, run: &mut InspectRun) -> bool {
        let waited = run.since.elapsed();
        match run.stage {
            Stage::Collecting => {
                if run.found.is_none() {
                    return self.open_some(tree, run);
                }
                let Some((files, read)) = run.found.as_ref().and_then(|rx| rx.try_recv().ok())
                else {
                    return true;
                };
                run.found = None;
                if files.is_empty() {
                    self.inspect_status = None;
                    let what = if run.req.cleanup {
                        "clean up"
                    } else {
                        "inspect"
                    };
                    self.notice = Some(format!(
                        "No files to {what} in {}",
                        run.req.scope.title(&self.root_dir)
                    ));
                    return false;
                }
                // Open editors, else hidden ones (as many as allowed),
                // opened a few a frame from the texts the worker read.
                let open = self.all_docs();
                for p in &files {
                    if let Some((e, _)) = open.iter().find(|(_, q)| q == p) {
                        run.add_editor(*e, p.clone(), false);
                    }
                }
                run.to_open = read
                    .into_iter()
                    .filter(|(p, ..)| !open.iter().any(|(_, q)| q == p))
                    .take(MAX_OPENED)
                    .collect();
                run.files = files;
                self.inspect_status = Some(format!(
                    "{}: {} files…",
                    if run.req.cleanup {
                        "Code Cleanup"
                    } else {
                        "Inspecting code"
                    },
                    run.files.len()
                ));
                self.open_some(tree, run)
            }
            Stage::Opening => {
                let ready =
                    run.editors
                        .iter()
                        .all(|(e, _)| match self.analysis.diagnostics_ready(*e) {
                            Some(_) => self.analysis.settled(*e),
                            // A server still starting (a cold one, S21)
                            // takes the file once it's up: waited for.
                            None => waited >= OPEN_WAIT && !self.analysis.any_starting(),
                        });
                if !ready && waited < SERVER_WAIT {
                    self.wake_inspection_later(tree);
                    return true;
                }
                run.stage = Stage::Analyzing;
                run.since = Instant::now();
                true
            }
            Stage::Analyzing => {
                // As commit checks' Analyze code (D-652): the files saved
                // as far as their servers know, the servers idle, the
                // problems asked again and answered; OxIDE's own
                // inspections done for the text as it is.
                let saved_at = *run.saved_at.get_or_insert_with(|| {
                    for (e, _) in &run.editors {
                        self.analysis.notify_saved(*e);
                    }
                    Instant::now()
                });
                let busy = run
                    .editors
                    .iter()
                    .any(|(e, _)| self.analysis.server_busy(*e));
                if busy {
                    run.idle_since = None;
                    run.repulled = false;
                } else if run.idle_since.is_none() {
                    run.idle_since = Some(Instant::now());
                }
                let quiet = saved_at.elapsed() >= CHECK_START
                    && run.idle_since.is_some_and(|t| t.elapsed() >= IDLE);
                if quiet && !run.repulled {
                    for (e, _) in &run.editors {
                        self.analysis.repull_diagnostics(*e);
                    }
                    run.repulled = true;
                }
                let local_done = run.editors.iter().all(|(e, p)| {
                    !self.local_runner.inspects(p) || self.local_runner.current(tree, *e)
                });
                let servers_ready = quiet
                    && run.repulled
                    && run
                        .editors
                        .iter()
                        .all(|(e, _)| self.analysis.diagnostics_ready(*e).unwrap_or(true));
                let ready = servers_ready && local_done;
                // Servers get SERVER_WAIT; OxIDE's own inspections are
                // waited for (each run is bounded: a plugin's by its
                // deadline), up to LOCAL_WAIT, after which the report says
                // it's incomplete.
                let local_waited = !local_done && waited < LOCAL_WAIT;
                if !ready && (waited < SERVER_WAIT || local_waited) {
                    if servers_ready || waited >= SERVER_WAIT {
                        // Only OxIDE's own are left: each run wakes the
                        // window when it finishes, so no polling, just
                        // the deadline.
                        // Asked for once: timers aren't replaced, they'd
                        // pile up a frame at a time.
                        if !run.local_deadline {
                            run.local_deadline = true;
                            tree.invalidate_at(
                                oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0),
                                Instant::now() + LOCAL_WAIT.saturating_sub(waited),
                            );
                        }
                    } else {
                        self.wake_inspection_later(tree);
                    }
                    return true;
                }
                run.incomplete = !local_done;
                run.servers_late = !servers_ready;
                run.skipped = self.skipped_files(run);
                run.failed = self.run_failures(run);
                if run.req.cleanup {
                    run.queue = run.editors.iter().map(|(e, _)| *e).collect();
                    run.stage = Stage::Cleaning;
                    run.since = Instant::now();
                    return true;
                }
                let results = self.inspection_results(tree, run);
                // `oxide inspect` (S21) takes them.
                if matches!(self.batch, Some(crate::batch::Batch::Inspect { .. })) {
                    self.batch_results = Some(results.clone());
                }
                let n = results.items.len();
                let incomplete = results.incomplete.clone();
                self.problems.show_inspection(results);
                self.show_tool_window(
                    tree,
                    &oxide_ui::kit::Action::new("toolwindow.problems"),
                    true,
                );
                self.inspect_status = None;
                let found = match n {
                    0 => "no problems found".to_string(),
                    1 => "1 problem".to_string(),
                    n => format!("{n} problems"),
                };
                self.notice = Some(match &incomplete {
                    Some(why) => format!("Inspection incomplete ({why}): {found}"),
                    None => format!("Inspection finished: {found}"),
                });
                false
            }
            Stage::Cleaning => self.step_cleanup(tree, run),
        }
    }

    /// Hidden editors for the run's files read, as many as fit in a
    /// frame's budget (at least one), then on to Opening (D-718).
    fn open_some(&mut self, tree: &mut WidgetTree, run: &mut InspectRun) -> bool {
        let start = Instant::now();
        while let Some((p, text, format)) = run.to_open.pop_front() {
            if let Some(e) = self.hidden_editor(tree, run, &p, &text, format) {
                run.add_editor(e, p, true);
            }
            if start.elapsed() >= OPEN_BUDGET {
                break;
            }
        }
        if !run.to_open.is_empty() {
            // The rest next frame.
            tree.invalidate_at(oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0), Instant::now());
            return true;
        }
        run.stage = Stage::Opening;
        run.since = Instant::now();
        self.wake_inspection_later(tree);
        true
    }

    /// How many hidden editors are still to open (tests).
    #[cfg(test)]
    pub(crate) fn inspection_to_open(&self) -> Option<usize> {
        self.inspect_run.as_ref().map(|r| r.to_open.len())
    }

    /// An editor of its own for a file of the run (its text read on the
    /// worker), hidden.
    fn hidden_editor(
        &mut self,
        tree: &mut WidgetTree,
        run: &mut InspectRun,
        path: &Path,
        text: &str,
        format: oxide_text::FileFormat,
    ) -> Option<WidgetId> {
        let mut view =
            EditorView::new(text, Some(path.to_path_buf()), (self.highlighter_for)(path));
        view.buffer.set_format(format);
        view.buffer.track_changes();
        view.buffer.mark_saved();
        let host = match run.host {
            Some(h) => h,
            None => {
                let root = tree.root()?;
                let h = tree.add_child(root, Panel::new(Default::default()));
                tree.set_hidden(h, true);
                run.host = Some(h);
                h
            }
        };
        Some(tree.add_child(host, view))
    }

    /// The settings changed: a run's profile as they have it now, and a new
    /// id, so its files are inspected again with it.
    ///
    /// Every run, including one that started with the window's profile:
    /// if the window's has changed to another, the run's own is needed
    /// now, and if it changed to the run's, none is.
    pub(crate) fn refresh_run_profile(&mut self) {
        let Some(req) = self.inspect_run.as_ref().map(|r| r.req.clone()) else {
            return;
        };
        let resolver = self.own_run_resolver(&req);
        if let Some(run) = &mut self.inspect_run {
            run.resolver = resolver;
            run.resolver_id = next_run_id();
        }
    }

    /// The inspections a run asks for in its own editors, when not all:
    /// Run Inspection by Name's one, or Code Cleanup's (those whose fixes
    /// it applies). What else would be found there isn't shown or used.
    fn run_only_ids(&self, req: &InspectRequest) -> Option<Arc<HashSet<String>>> {
        if let Some(only) = &req.only {
            return Some(Arc::new(HashSet::from([only.clone()])));
        }
        req.cleanup.then(|| {
            Arc::new(
                self.analysis
                    .resolver
                    .defs
                    .values()
                    .filter(|d| d.cleanup)
                    .map(|d| d.id.clone())
                    .collect(),
            )
        })
    }

    /// The run's files whose checks failed, and the first reason: only
    /// checks the run has on (its profile, and its one inspection or
    /// Cleanup's), not those run for the window's profile alone.
    fn run_failures(&self, run: &InspectRun) -> Option<(usize, String)> {
        let resolver = run.resolver.as_ref().unwrap_or(&self.analysis.resolver);
        let mut files = 0;
        let mut first = None;
        for (e, path) in &run.editors {
            let mut its = self.local_runner.failures(*e).iter().filter(|(id, _)| {
                run.only_ids.as_ref().is_none_or(|o| o.contains(id))
                    && resolver.enabled_in(id, path)
            });
            if let Some((_, why)) = its.next() {
                files += 1;
                first.get_or_insert_with(|| why.clone());
            }
        }
        first.map(|why| (files, why))
    }

    /// The run's files that OxIDE's own inspections apply to but never
    /// looked at: no editor (past [`MAX_OPENED`], or unreadable), or too
    /// big to inspect.
    fn skipped_files(&self, run: &InspectRun) -> usize {
        // Only checks the run uses count: its profile's, and its one
        // inspection or Cleanup's (as for its failures).
        let resolver = run.resolver.as_ref().unwrap_or(&self.analysis.resolver);
        let wanted = |p: &Path| {
            self.local_runner.inspects_with(p, |id| {
                run.only_ids.as_ref().is_none_or(|o| o.contains(id)) && resolver.enabled_in(id, p)
            })
        };
        let opened: HashSet<&Path> = run.editors.iter().map(|(_, p)| p.as_path()).collect();
        let unopened = run
            .files
            .iter()
            .filter(|p| !opened.contains(p.as_path()) && wanted(p))
            .count();
        let too_big = run
            .editors
            .iter()
            .filter(|(e, p)| self.local_runner.too_big(*e) && wanted(p))
            .count();
        unopened + too_big
    }

    /// The run's own profile, when it isn't the window's.
    fn own_run_resolver(&self, req: &InspectRequest) -> Option<std::rc::Rc<Resolver>> {
        (Store::from_settings(&self.settings).current != req.profile)
            .then(|| std::rc::Rc::new(self.run_resolver(req)))
    }

    /// The run's profile, for resolving its problems.
    fn run_resolver(&self, req: &InspectRequest) -> Resolver {
        let mut store = Store::from_settings(&self.settings);
        if store.profile_named(&req.profile).is_some() {
            store.current = req.profile.clone();
        }
        let mut r = Resolver::new(self.analysis.resolver.contributions.clone(), &store);
        // The project's scopes as matched now (D-724).
        r.root = self.analysis.resolver.root.clone();
        r.scopes = self.analysis.resolver.scopes.clone();
        r
    }

    /// What the run found, through its profile (and its one inspection).
    fn inspection_results(&mut self, tree: &mut WidgetTree, run: &InspectRun) -> InspectionResults {
        let resolver = self.run_resolver(&run.req);
        let mut items = Vec::new();
        for p in &run.files {
            let raw: Vec<Diagnostic> = match run.editors.iter().find(|(_, q)| q == p) {
                Some((e, _)) => self.analysis.raw_diagnostics_of(tree, *e),
                None => self.analysis.checked_of(p).to_vec(),
            };
            for mut d in raw {
                let Some(level) = resolver.level(p, &d) else {
                    continue;
                };
                if !level.shown()
                    || d.severity == oxide_lsp::Severity::Hint && level == Level::Information
                {
                    continue;
                }
                let id = resolver
                    .id_of(p, &d)
                    .unwrap_or_else(|| d.source.clone().unwrap_or_else(|| "other".into()));
                if run.req.only.as_ref().is_some_and(|o| *o != id) {
                    continue;
                }
                let def = resolver.defs.get(&id);
                d.severity = level.lsp();
                items.push(crate::problems::InspectionItem {
                    path: p.clone(),
                    title: def.map_or_else(|| id.clone(), |d| d.title.clone()),
                    group: def.map_or_else(|| vec!["Other".to_string()], |d| d.group.clone()),
                    id,
                    level: level.title().to_string(),
                    diagnostic: d,
                    excluded: false,
                });
            }
        }
        let name = match &run.req.only {
            Some(id) => resolver
                .defs
                .get(id)
                .map_or_else(|| id.clone(), |d| d.title.clone()),
            None => run.req.profile.clone(),
        };
        InspectionResults {
            title: format!("{name} on {}", run.req.scope.title(&self.root_dir)),
            items,
            incomplete: incomplete_note(run),
        }
    }

    /// Code Cleanup, a file at a time: OxIDE's own fixes at once, the
    /// server's asked for and applied when they come (`cleanup_fixes`).
    fn step_cleanup(&mut self, tree: &mut WidgetTree, run: &mut InspectRun) -> bool {
        // A big file's suppression comments still being found for the
        // same text, or (it was edited meanwhile) its own inspections not
        // yet current for the new text: nothing to do again until they're
        // in (not each frame, D-367). The worker and the local runner wake
        // the window when they finish; one timer at the deadline.
        if let Some((editor, since, version)) = run.suppress_wait {
            let path = run
                .editors
                .iter()
                .find(|(e, _)| *e == editor)
                .map(|(_, p)| p.clone());
            let same = tree
                .get_mut_quiet::<EditorView>(editor)
                .is_some_and(|e| e.buffer.version() == version);
            let finding = same
                && path
                    .as_ref()
                    .is_some_and(|p| self.analysis.resolver.finding_suppressions(p));
            let behind = !same
                && path.as_ref().is_some_and(|p| self.local_runner.inspects(p))
                && !self.local_runner.current(tree, editor);
            if finding || behind {
                if since.elapsed() < FIX_WAIT {
                    self.arm_suppress_deadline(tree, run, since);
                    return true;
                }
                // Not in time: the file is left, and the run says so.
                run.suppress_wait = None;
                run.incomplete = true;
                run.suppress_skipped |= finding;
                run.queue.retain(|e| *e != editor);
            }
        }
        if let Some((_, since)) = run.waiting {
            if since.elapsed() < FIX_WAIT {
                self.wake_inspection_later(tree);
                return true;
            }
            // No answer: on to the next.
            run.waiting = None;
        }
        // A file a fix changed: its problems for the new text first
        // (sent to its server and answered, OxIDE's own run again).
        if let Some((editor, since)) = run.stale {
            let local = run
                .editors
                .iter()
                .find(|(e, _)| *e == editor)
                .is_some_and(|(_, p)| self.local_runner.inspects(p));
            let fresh = self.analysis.synced(tree, editor)
                && self.analysis.diagnostics_ready(editor).unwrap_or(true)
                && (!local || self.local_runner.current(tree, editor));
            if !fresh && since.elapsed() < FIX_WAIT {
                self.wake_inspection_later(tree);
                return true;
            }
            // Its own inspections of the new text didn't finish in time:
            // what's left in it wasn't seen.
            if local && !self.local_runner.current(tree, editor) {
                run.incomplete = true;
            }
            // Nor did its server answer for it.
            if !self.analysis.diagnostics_ready(editor).unwrap_or(true) {
                run.servers_late = true;
            }
            run.stale = None;
        }
        let resolver = self.run_resolver(&run.req);
        while let Some(editor) = run.queue.pop_front() {
            // Each file a few rounds at most: fixes that leave what they
            // fix can't keep it going (D-719).
            let round = run.rounds.entry(editor).or_default();
            *round += 1;
            if *round > MAX_ROUNDS {
                continue;
            }
            let Some(path) = run
                .editors
                .iter()
                .find(|(e, _)| *e == editor)
                .map(|(_, p)| p.clone())
            else {
                continue;
            };
            let raw = self.analysis.raw_diagnostics_of(tree, editor);
            let cleanup: Vec<Diagnostic> = raw
                .into_iter()
                .filter(|d| {
                    resolver.level(&path, d).is_some()
                        && resolver
                            .id_of(&path, d)
                            .and_then(|id| resolver.defs.get(&id))
                            .is_some_and(|def| def.cleanup)
                })
                .collect();
            if cleanup.is_empty() {
                continue;
            }
            // OxIDE's own first: their fixes are known.
            let version = tree
                .get_mut_quiet::<EditorView>(editor)
                .map_or(0, |e| e.buffer.version());
            let mut ids: Vec<String> = cleanup
                .iter()
                .filter_map(|d| resolver.id_of(&path, d))
                .collect();
            ids.dedup();
            let mut local_fixed = false;
            let mut pending = false;
            for id in &ids {
                // Only a fix that changed the text counts (`Some(0)`: none
                // applied, D-719).
                match self.fix_local_all(tree, editor, Some(&path), version, id) {
                    Ok(Some(n)) if n > 0 => {
                        run.fixed += n;
                        local_fixed = true;
                        break;
                    }
                    Err(crate::inspect::SuppressionsPending) => {
                        pending = true;
                        break;
                    }
                    Ok(_) => {}
                }
            }
            if pending {
                // A big text's suppression comments are being found: this
                // file again once they're in (not a round of its own), for
                // as long as a server's fixes get; then it's left, and the
                // run says it's incomplete.
                let since = match run.suppress_wait {
                    Some((e, t, _)) if e == editor => t,
                    _ => Instant::now(),
                };
                if since.elapsed() < FIX_WAIT {
                    run.suppress_wait = Some((editor, since, version));
                    if let Some(r) = run.rounds.get_mut(&editor) {
                        *r -= 1;
                    }
                    run.queue.push_front(editor);
                    // The worker wakes the window when they're in; one
                    // frame at the deadline.
                    self.arm_suppress_deadline(tree, run, since);
                    return true;
                }
                run.suppress_wait = None;
                run.incomplete = true;
                run.suppress_skipped = true;
                continue;
            }
            run.suppress_wait = None;
            if local_fixed {
                // Its text changed: the server's fixes once its problems
                // are for the new text.
                run.queue.push_front(editor);
                run.stale = Some((editor, Instant::now()));
                self.wake_inspection_later(tree);
                return true;
            }
            let server: Vec<Diagnostic> = cleanup
                .into_iter()
                .filter(|d| {
                    !self.local_runner.contributions.iter().any(|c| {
                        c.local
                            .as_ref()
                            .is_some_and(|(s, _)| d.source.as_deref() == Some(s))
                    })
                })
                .collect();
            if !server.is_empty() && self.analysis.fix_all(tree, editor, &server) {
                run.waiting = Some((editor, Instant::now()));
                self.wake_inspection_later(tree);
                return true;
            }
        }
        // Done: hidden editors' files saved.
        for e in &run.hidden {
            if let Some(v) = tree.get_mut_quiet::<EditorView>(*e)
                && v.is_dirty()
            {
                v.save();
            }
        }
        self.inspect_status = None;
        let n = run.fixed;
        let fixed = match n {
            0 => "nothing to clean up".to_string(),
            1 => "1 problem fixed".into(),
            n => format!("{n} problems fixed"),
        };
        // Files whose own inspections didn't finish in time weren't
        // cleaned up: said apart from what was fixed. Their checks as of
        // the last passes, after its fixes.
        // And files the fixes made too big to inspect again.
        run.skipped = self.skipped_files(run);
        run.failed = self.run_failures(run);
        let why = incomplete_note(run);
        self.notice = Some(match why {
            Some(why) => {
                let fixed = if n == 0 {
                    "nothing fixed".to_string()
                } else {
                    fixed
                };
                format!("Code Cleanup incomplete ({why}): {fixed}")
            }
            None => format!("Code Cleanup: {fixed}"),
        });
        if let Some((reformat, imports)) = run.req.then_save {
            let editors: Vec<WidgetId> = run.editors.iter().map(|(e, _)| *e).collect();
            if reformat || imports {
                self.start_format_run(tree, editors, crate::FormatRun::saving(reformat, imports));
            } else {
                for e in editors {
                    self.save_editor(tree, e);
                }
            }
        }
        false
    }

    /// The server's fixes for a Code Cleanup file came (D-713): applied to
    /// that editor; whether they were the run's.
    pub(crate) fn cleanup_fixes(&mut self, tree: &mut WidgetTree) -> bool {
        let Some(run) = self.inspect_run.as_mut() else {
            return false;
        };
        let Some((editor, _)) = run.waiting else {
            return false;
        };
        let Some((e, version, per)) = self.analysis.fix_all_result.take() else {
            return false;
        };
        if e != editor {
            self.analysis.fix_all_result = Some((e, version, per));
            return false;
        }
        run.waiting = None;
        let uri = self.analysis.uri_of(editor);
        if let (Some((edit, n)), Some(v)) = (
            inspect::merge_fixes(&per),
            tree.get_mut_quiet::<EditorView>(editor),
        ) && v.buffer.version() == version
        {
            let edits: Vec<(oxide_lsp::Range, String)> = edit
                .changes
                .iter()
                .filter_map(|c| match c {
                    oxide_lsp::FileChange::Edit { uri: u, edits, .. }
                        if Some(u) == uri.as_ref() =>
                    {
                        Some(edits.clone())
                    }
                    _ => None,
                })
                .flatten()
                .collect();
            if !edits.is_empty() {
                let edits = workspace_edit::char_edits(&v.buffer, &edits);
                for r in v.apply_edits_keeping_caret(edits) {
                    tree.invalidate(r);
                }
                if let Some(run) = self.inspect_run.as_mut() {
                    run.fixed += n;
                    // Its text changed: the next step waits for its
                    // problems, OxIDE's own included, for the new text, so
                    // what's reported at the end is for the cleaned text.
                    run.stale = Some((editor, Instant::now()));
                }
            }
        }
        true
    }
}

/// Inspect Code's results, as the Problems window's Inspection Results tab
/// shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InspectionResults {
    /// "Project Default on Project 'app'".
    pub title: String,
    pub items: Vec<crate::problems::InspectionItem>,
    /// Why the run didn't inspect everything (a check failed, or files
    /// weren't inspected in time); `None` when it did.
    pub incomplete: Option<String>,
}

/// Why a run's report is incomplete, if it is: checks that failed, files
/// OxIDE's own inspections never looked at, or didn't finish in time, or
/// noinspection comments Code Cleanup didn't read in time, or language
/// servers that hadn't answered.
fn incomplete_note(run: &InspectRun) -> Option<String> {
    incomplete_reason(
        run.failed.as_ref(),
        run.skipped,
        run.suppress_skipped,
        run.incomplete,
        run.servers_late,
    )
}

/// [`incomplete_note`]'s reason, from what the run recorded: the first
/// that applies, in that order.
fn incomplete_reason(
    failed: Option<&(usize, String)>,
    skipped: usize,
    suppress_late: bool,
    local_late: bool,
    servers_late: bool,
) -> Option<String> {
    if let Some(f) = failed {
        return Some(failed_note(f));
    }
    match skipped {
        0 => {}
        1 => return Some("1 file wasn't inspected (too many files, unreadable or too big)".into()),
        n => {
            return Some(format!(
                "{n} files weren't inspected (too many files, unreadable or too big)"
            ));
        }
    }
    // Code Cleanup left a file whose noinspection comments weren't read
    // in time (D-1797190759).
    if suppress_late {
        return Some("a file's noinspection comments weren't read in time".into());
    }
    if local_late {
        return Some("some files weren't inspected in time".into());
    }
    servers_late.then(|| "language servers didn't finish in time".to_string())
}

/// What a run says of files whose checks failed: how many, and the
/// first reason.
fn failed_note((n, why): &(usize, String)) -> String {
    let files = if *n == 1 { "1 file" } else { "files" };
    let count = if *n == 1 {
        String::new()
    } else {
        format!("{n} ")
    };
    format!("checks failed on {count}{files}: {why}")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run whose language servers hadn't answered when the wait ran out
    /// isn't reported complete, even when OxIDE's own checks all finished.
    #[test]
    fn late_servers_make_a_report_incomplete() {
        assert_eq!(incomplete_reason(None, 0, false, false, false), None);
        assert_eq!(
            incomplete_reason(None, 0, false, false, true).as_deref(),
            Some("language servers didn't finish in time")
        );
        // A more specific reason comes first.
        assert_eq!(
            incomplete_reason(None, 0, false, true, true).as_deref(),
            Some("some files weren't inspected in time")
        );
        assert_eq!(
            incomplete_reason(None, 0, true, true, true).as_deref(),
            Some("a file's noinspection comments weren't read in time")
        );
        assert!(
            incomplete_reason(None, 2, true, false, true)
                .unwrap()
                .starts_with("2 files weren't inspected")
        );
    }

    #[test]
    fn tests_are_told_by_folder_and_name() {
        for p in [
            "tests/a.rs",
            "src/test/b.rs",
            "benches/c.rs",
            "src/a_test.go",
            "test_x.py",
            "a.test.ts",
            "b.spec.js",
        ] {
            assert!(is_test_path(Path::new(p)), "{p}");
        }
        for p in [
            "src/main.rs",
            "src/testing.rs",
            "latest.rs",
            "src/contest/a.rs",
        ] {
            assert!(!is_test_path(Path::new(p)), "{p}");
        }
    }

    #[test]
    fn scopes_find_their_files() {
        let dir = std::env::temp_dir().join(format!("oxide-inspect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("tests")).unwrap();
        std::fs::create_dir_all(dir.join("target")).unwrap();
        for f in ["src/a.rs", "src/b.txt", "tests/t.rs", "target/x.rs", "c.rs"] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let rs = |p: &Path| p.extension().is_some_and(|e| e == "rs");
        let excluded = vec!["target".to_string()];
        let rel = |v: Vec<PathBuf>| -> Vec<String> {
            v.iter()
                .map(|p| p.strip_prefix(&dir).unwrap().display().to_string())
                .collect()
        };
        assert_eq!(
            rel(scope_files(
                &dir,
                &excluded,
                &InspectScope::Project,
                true,
                &[],
                &rs
            )),
            ["c.rs", "src/a.rs", "tests/t.rs"]
        );
        assert_eq!(
            rel(scope_files(
                &dir,
                &excluded,
                &InspectScope::Project,
                false,
                &[],
                &rs
            )),
            ["c.rs", "src/a.rs"]
        );
        assert_eq!(
            rel(scope_files(
                &dir,
                &excluded,
                &InspectScope::Directory(dir.join("src")),
                true,
                &[],
                &rs
            )),
            ["src/a.rs"]
        );
        // The Project view's selection (D-739): its folders walked
        // leaving out excluded and ignored files, tests as asked.
        std::fs::create_dir_all(dir.join("src/target")).unwrap();
        std::fs::write(dir.join("src/target/y.rs"), "").unwrap();
        std::fs::write(dir.join("src/.DS_Store"), "").unwrap();
        let excluded = vec!["target".to_string(), "=.DS_Store".into()];
        let any = |_: &Path| true;
        let chosen =
            InspectScope::Selection(vec![dir.join("src"), dir.join("tests"), dir.join("c.rs")]);
        assert_eq!(
            rel(scope_files(&dir, &excluded, &chosen, true, &[], &any)),
            ["c.rs", "src/a.rs", "src/b.txt", "tests/t.rs"]
        );
        assert_eq!(
            rel(scope_files(&dir, &excluded, &chosen, false, &[], &any)),
            ["c.rs", "src/a.rs", "src/b.txt"]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
