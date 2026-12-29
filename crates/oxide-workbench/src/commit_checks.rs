//! Commit checks (D-652), as IntelliJ's non-modal commit runs them
//! (`NonModalCommitWorkflowHandler`, `CommitCheck.ExecutionOrder`):
//!
//! 1. **Modifications** (`MODIFICATION`): Optimize imports and Reformat
//!    code on the files being committed (S3's format run, saving), then
//!    the profiles' checks (Rust's Run rustfmt), each off the UI thread; a
//!    failed one asks "Would you like to commit anyway?".
//! 2. **Advanced checks** (`POST_COMMIT`): Analyze code (the files'
//!    errors and warnings, from their language servers) and Check TODO
//!    (TODO items the commit adds or edits). With **Run advanced checks
//!    after a commit is done** (on to start) they run after the commit and
//!    say "Commit contains problems"; otherwise before it, and problems
//!    stop it with **Commit Anyway**.
//!
//! Files no editor has open are opened in editors of their own, hidden,
//! for their language servers, and closed when the checks are done.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_lsp::{Diagnostic, Severity};
use oxide_ui::kit::widgets::{Dialog, Panel};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_vcs::{CommitOptions, Committed, Repository, Revision};

use crate::change_view::{self, Step};
use crate::commit::ChecksRow;
use crate::profile::CheckFailure;
use crate::{FormatRun, Workbench, git, todo, usages};

/// How long a server may take to load before the checks go on without
/// it (IntelliJ waits for smart mode).
const SERVER_WAIT: Duration = Duration::from_secs(60);
/// How long a server has to start the check a save asks for.
const CHECK_START: Duration = Duration::from_secs(3);
/// How long the servers stay idle before their problems are taken.
const IDLE: Duration = Duration::from_secs(1);
/// How long a new hidden editor waits to be taken up by a server.
const OPEN_WAIT: Duration = Duration::from_secs(2);

/// A commit asked for: what, with which message, amending or not, and
/// pushing after.
#[derive(Clone, Debug, PartialEq)]
pub struct CommitRequest {
    pub files: Vec<PathBuf>,
    pub message: String,
    pub amend: bool,
    /// With `amend`, an earlier commit to amend instead of the last (S24).
    pub amend_target: Option<String>,
    pub push: bool,
    /// Files only partly ticked (D-653), and what's left out of each.
    pub parts: Vec<(PathBuf, crate::partial::Selection)>,
    /// The staging area's commit (D-655): what's staged (`Some(false)`),
    /// or every tracked change (`Some(true)`, Commit All).
    pub stage: Option<bool>,
    /// New Change or Split, where the system has a current change.
    pub step: Option<Step>,
}

impl CommitRequest {
    /// "Commit" or "Commit and Push" (the buttons' words).
    pub fn action_text(&self) -> &'static str {
        if let Some(step) = self.step {
            return step.title();
        }
        match (self.push, self.amend) {
            (true, _) => "Commit and Push",
            (false, true) => "Amend Commit",
            (false, false) => "Commit",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// Hidden editors opened; waiting for their servers.
    Opening,
    Formatting,
    /// The next profile check to run.
    Profile(usize),
    /// A profile check running (or its failure asked about).
    ProfileWaiting(usize),
    Analyzing,
    TodoWaiting,
    /// Run Tests (S22): its configuration started, its end awaited.
    Testing,
}

/// A TODO item found (D-652): where, and whether the commit added or
/// edited it (else it's in a changed fragment).
#[derive(Clone, Debug, PartialEq)]
pub struct TodoHit {
    pub path: PathBuf,
    pub line: u32,
    /// UTF-16 columns on the line.
    pub start: u32,
    pub end: u32,
    pub added: bool,
}

/// What Check TODO found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TodoFound {
    pub hits: Vec<TodoHit>,
    pub skipped: usize,
}

/// What the advanced checks found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub analysis: Vec<(PathBuf, Vec<Diagnostic>)>,
    pub todo: TodoFound,
    /// Run Tests failed (S22): how.
    pub tests: Option<String>,
}

impl Found {
    fn errors_warnings(&self) -> (usize, usize) {
        let all = self.analysis.iter().flat_map(|(_, d)| d);
        let errors = all
            .clone()
            .filter(|d| d.severity == Severity::Error)
            .count();
        (errors, all.count() - errors)
    }

    /// Nothing to report (`TodoCommitProblem`: TODO items, or files
    /// the check had to skip).
    pub fn is_empty(&self) -> bool {
        self.analysis.iter().all(|(_, d)| d.is_empty())
            && self.todo.hits.is_empty()
            && self.todo.skipped == 0
            && self.tests.is_none()
    }

    /// Each check's problem, as IntelliJ words it: "2 errors and 1
    /// warning" (`CodeAnalysisCommitProblem`), "3 TODO".
    pub fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        let (e, w) = self.errors_warnings();
        if e + w > 0 {
            let count = |n: usize, one: &str, many: &str| {
                format!("{n} {}", if n == 1 { one } else { many })
            };
            let parts: Vec<String> = [
                (e > 0).then(|| count(e, "error", "errors")),
                (w > 0).then(|| count(w, "warning", "warnings")),
            ]
            .into_iter()
            .flatten()
            .collect();
            out.push(format!("Code Analysis: {}", parts.join(" and ")));
        }
        if !self.todo.hits.is_empty() || self.todo.skipped > 0 {
            out.push(format!("{} TODO", self.todo.hits.len()));
        }
        out.extend(self.tests.clone());
        out
    }
}

/// What the checks row's links do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    Stop,
    CommitAnyway,
    ReviewAnalysis,
    ReviewTodo,
    Ignore,
}

/// The checks row: what it shows, the commit waiting on it (checks
/// failed before it), and what was found.
pub struct Shown {
    pub actions: Vec<RowAction>,
    pub waiting: Option<CommitRequest>,
    pub found: Found,
}

/// The checks under way.
pub struct CheckRun {
    /// Which run this is: results of work a stopped one left going are
    /// told from its own by it.
    id: u64,
    /// The commit to make after (`None`: they run after the commit).
    req: Option<CommitRequest>,
    files: Vec<PathBuf>,
    /// The revision the commit's changes are against (TODO's old text);
    /// `None` for the first.
    base: Option<Revision>,
    stage: Stage,
    since: Instant,
    reformat: bool,
    imports: bool,
    /// Cleanup (D-713): Code Cleanup on the files first; started yet.
    cleanup: bool,
    cleaning: bool,
    profile: Vec<crate::profile::CommitCheck>,
    analyze: bool,
    todo: bool,
    /// Run Tests (S22): the configuration to run.
    tests: Option<String>,
    editors: Vec<WidgetId>,
    found: Found,
    /// Analyze code told the servers the files are saved (they check
    /// them again), at this time.
    saved_at: Option<Instant>,
    /// Since when the servers have been idle, and whether the problems
    /// were asked for again since.
    idle_since: Option<Instant>,
    repulled: bool,
    /// A profile check's failure asked about: the dialog and its answer.
    dialog: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
}

/// A commit being made, for the checks after it. Commits' ends are handled
/// a moment after they're made, when the next may have been started: its
/// checks wait for `base`, which only its own commit sets.
pub struct Committing {
    files: Vec<PathBuf>,
    /// Once it's made: the id of the revision its changes are against
    /// (`None`: the first).
    base: Arc<OnceLock<Option<String>>>,
}

impl CheckRun {
    /// A failed check's question is open (tests).
    #[cfg(test)]
    pub fn asking(&self) -> bool {
        self.dialog.is_some()
    }

    /// Answer it as a click would (tests): 0 commits, 1 cancels.
    #[cfg(test)]
    pub fn answer_for_tests(&self, i: usize) {
        if let Some((_, c)) = &self.dialog {
            c.set(Some(i));
        }
    }
}

impl Workbench {
    /// Commit pressed (D-652): the checks that run before it, then the
    /// commit; or the commit straight away when none do.
    pub(crate) fn start_commit(&mut self, tree: &mut WidgetTree, req: CommitRequest) {
        // Its warnings first (S24): CRLF, detached HEAD, a rebase.
        let Some(req) = self.warn_before_commit(tree, req) else {
            return;
        };
        // Another commit's checks before it: wait for them. The last
        // commit's, after it: set aside for this one.
        match &self.check_run {
            Some(run) if run.req.is_some() => {
                self.notice = Some("Commit checks are running".into());
                return;
            }
            Some(_) => self.end_checks(tree),
            None => {}
        }
        self.clear_checks_row(tree);
        let s = &self.settings;
        let reformat = s.bool("commit.check.reformat");
        let imports = s.bool("commit.check.imports");
        let cleanup = s.bool("commit.check.cleanup");
        let profile: Vec<crate::profile::CommitCheck> = self
            .profile_commit_checks
            .iter()
            .filter(|c| s.bool(c.setting))
            .cloned()
            .collect();
        let before = !s.bool("commit.postpone_slow_checks");
        let analyze = before && s.bool("commit.check.analyze");
        let todo = before && s.bool("commit.check.todo");
        let tests = before.then(|| self.tests_check()).flatten();
        let files: Vec<PathBuf> = req.files.iter().filter(|p| p.is_file()).cloned().collect();
        if files.is_empty()
            || !(reformat
                || imports
                || cleanup
                || analyze
                || todo
                || tests.is_some()
                || !profile.is_empty())
        {
            self.do_commit(tree, req);
            return;
        }
        let run = CheckRun {
            id: self.next_check_run(),
            req: Some(req),
            files,
            base: Some(Revision::Current),
            stage: Stage::Opening,
            since: Instant::now(),
            reformat,
            imports,
            cleanup,
            cleaning: false,
            profile,
            analyze,
            todo,
            tests,
            editors: Vec::new(),
            found: Found::default(),
            saved_at: None,
            idle_since: None,
            repulled: false,
            dialog: None,
        };
        self.begin_checks(tree, run);
    }

    /// The last commit started, once it's made: its files, and the
    /// revision its changes are against. `None` while it's being made,
    /// whatever other commit has just ended.
    pub(crate) fn committed(&mut self) -> Option<(Vec<PathBuf>, Option<Revision>)> {
        let base = self.committing.as_ref()?.base.get()?.clone();
        let base = base.map(Revision::Id);
        Some((self.committing.take()?.files, base))
    }

    fn next_check_run(&mut self) -> u64 {
        self.check_runs += 1;
        // What earlier runs left isn't this one's.
        self.check_results.clear();
        self.todo_found = None;
        self.check_runs
    }

    /// A profile's check done, for the run `run`: kept if that's the last.
    pub(crate) fn commit_checked(&mut self, run: u64, i: usize, result: Result<(), CheckFailure>) {
        if run == self.check_runs {
            self.check_results.insert(i, result);
        }
    }

    /// Check TODO done, for the run `run`: kept if that's the last.
    pub(crate) fn todo_checked(&mut self, run: u64, found: TodoFound) {
        if run == self.check_runs {
            self.todo_found = Some(found);
        }
    }

    /// After a commit (D-652): the advanced checks on what it committed,
    /// when they're postponed.
    pub(crate) fn start_post_checks(
        &mut self,
        tree: &mut WidgetTree,
        files: Vec<PathBuf>,
        base: Option<Revision>,
    ) {
        let s = &self.settings;
        if !s.bool("commit.postpone_slow_checks") || self.check_run.is_some() {
            return;
        }
        let (analyze, todo) = (s.bool("commit.check.analyze"), s.bool("commit.check.todo"));
        let tests = self.tests_check();
        let files: Vec<PathBuf> = files.into_iter().filter(|p| p.is_file()).collect();
        if files.is_empty() || !(analyze || todo || tests.is_some()) {
            return;
        }
        let run = CheckRun {
            id: self.next_check_run(),
            req: None,
            files,
            base,
            stage: Stage::Opening,
            since: Instant::now(),
            reformat: false,
            imports: false,
            cleanup: false,
            cleaning: false,
            profile: Vec::new(),
            analyze,
            todo,
            tests,
            editors: Vec::new(),
            found: Found::default(),
            saved_at: None,
            idle_since: None,
            repulled: false,
            dialog: None,
        };
        self.begin_checks(tree, run);
    }

    fn begin_checks(&mut self, tree: &mut WidgetTree, mut run: CheckRun) {
        // Editors for the files the servers are needed for.
        if run.reformat || run.imports || run.cleanup || run.analyze {
            run.editors = run
                .files
                .iter()
                .filter_map(|p| self.editor_for_check(tree, p))
                .collect();
        }
        self.check_run = Some(run);
        self.show_progress(tree, "Running commit checks…");
    }

    /// The editor showing `path`, or a hidden one opened for the checks.
    pub(crate) fn editor_for_check(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
    ) -> Option<WidgetId> {
        if let Some((e, _)) = self.all_docs().into_iter().find(|(_, p)| p == path) {
            return Some(e);
        }
        if let Some((e, _)) = self.check_docs.iter().find(|(_, p)| p == path) {
            return Some(*e);
        }
        let (text, format) = oxide_text::read_text(path).ok()?;
        let mut view = EditorView::new(
            &text,
            Some(path.to_path_buf()),
            (self.highlighter_for)(path),
        );
        view.buffer.set_format(format);
        view.buffer.track_changes();
        view.buffer.mark_saved();
        let host = match self.check_docs_host {
            Some(h) => h,
            None => {
                let root = tree.root()?;
                let h = tree.add_child(root, Panel::new(Default::default()));
                tree.set_hidden(h, true);
                self.check_docs_host = Some(h);
                h
            }
        };
        let e = tree.add_child(host, view);
        self.check_docs.push((e, path.to_path_buf()));
        Some(e)
    }

    /// The hidden editors' text as it is on disk now (one edit each, for
    /// their servers), marked saved.
    fn reload_check_docs(&mut self, tree: &mut WidgetTree) {
        for (e, path) in self.check_docs.clone() {
            let Ok((disk, _)) = oxide_text::read_text(&path) else {
                continue;
            };
            if let Some(v) = tree.get_mut_quiet::<EditorView>(e) {
                let now = v.buffer.text();
                if now != disk {
                    let (range, with) = crate::commit_box::smallest_edit(&now, &disk);
                    v.buffer.apply_edits(vec![(range, with)], 0);
                    v.buffer.mark_saved();
                }
            }
        }
    }

    /// The hidden editors closed (their servers told on the next sync).
    fn close_check_docs(&mut self, tree: &mut WidgetTree) {
        for (e, _) in self.check_docs.drain(..) {
            tree.remove(e);
        }
    }

    fn show_progress(&mut self, tree: &mut WidgetTree, text: &str) {
        self.commit.set_checks(
            tree,
            Some(&ChecksRow {
                warning: false,
                lines: vec![text.to_string()],
                links: vec!["Stop".into()],
            }),
        );
        self.checks_shown = Some(Shown {
            actions: vec![RowAction::Stop],
            waiting: None,
            found: Found::default(),
        });
    }

    fn clear_checks_row(&mut self, tree: &mut WidgetTree) {
        self.checks_shown = None;
        self.commit.set_checks(tree, None);
    }

    /// The checks stopped, or done: their editors closed.
    fn end_checks(&mut self, tree: &mut WidgetTree) {
        self.check_run = None;
        self.close_check_docs(tree);
    }

    /// Each frame: the checks moved on as far as they can.
    pub(crate) fn run_checks(&mut self, tree: &mut WidgetTree) {
        self.run_checks_row(tree);
        let Some(mut run) = self.check_run.take() else {
            return;
        };
        let keep = self.step_checks(tree, &mut run);
        if keep {
            self.check_run = Some(run);
        }
    }

    /// One step; whether the run goes on.
    fn step_checks(&mut self, tree: &mut WidgetTree, run: &mut CheckRun) -> bool {
        let waited = run.since.elapsed();
        match run.stage {
            Stage::Opening => {
                // Each file's server up and idle, or none for it.
                let ready = run
                    .editors
                    .iter()
                    .all(|e| match self.analysis.diagnostics_ready(*e) {
                        Some(_) => self.analysis.settled(*e),
                        None => waited >= OPEN_WAIT,
                    });
                if !ready && waited < SERVER_WAIT {
                    self.wake_checks_later(tree);
                    return true;
                }
                // Cleanup (D-713), IntelliJ's commit option: Code Cleanup
                // on the files, saving them; the hidden editors read them
                // again after.
                if run.cleanup && !run.cleaning {
                    if self.inspect_run.is_some() {
                        self.wake_checks_later(tree);
                        return true;
                    }
                    run.cleaning = true;
                    self.show_progress(tree, "Running commit checks: Cleaning up code…");
                    let req = crate::inspect_code::InspectRequest {
                        scope: crate::inspect_code::InspectScope::Files(run.files.clone()),
                        tests: true,
                        profile: crate::inspections::Store::from_settings(&self.settings).current,
                        only: None,
                        cleanup: true,
                        then_save: Some((false, false)),
                    };
                    self.start_inspection(tree, req);
                    return true;
                }
                if run.cleaning {
                    if self.inspect_run.is_some() {
                        self.wake_checks_later(tree);
                        return true;
                    }
                    run.cleaning = false;
                    run.cleanup = false;
                    self.reload_check_docs(tree);
                }
                run.stage = Stage::Formatting;
                run.since = Instant::now();
                if run.reformat || run.imports {
                    let text = if run.reformat {
                        "Running commit checks: Reformatting code…"
                    } else {
                        "Running commit checks: Optimizing imports…"
                    };
                    self.show_progress(tree, text);
                    let editors = run.editors.clone();
                    self.start_format_run(
                        tree,
                        editors,
                        FormatRun::saving(run.reformat, run.imports),
                    );
                }
                true
            }
            Stage::Formatting => {
                if self.format_run.is_some() {
                    return true;
                }
                run.stage = Stage::Profile(0);
                true
            }
            Stage::Profile(i) => {
                let Some(check) = run.profile.get(i).cloned() else {
                    // The profiles' checks may have changed the files on
                    // disk: the hidden editors read them again.
                    if !run.profile.is_empty() {
                        self.reload_check_docs(tree);
                    }
                    run.stage = Stage::Analyzing;
                    run.since = Instant::now();
                    if run.analyze {
                        self.show_progress(tree, "Running commit checks: Analyzing code…");
                    }
                    return true;
                };
                self.show_progress(tree, &format!("Running commit checks: {}…", check.title));
                let work = (check.prepare)(&self.settings, &self.root_dir);
                let files = run.files.clone();
                let id = run.id;
                self.git
                    .spawn(move |_| git::Done::CommitCheck(id, i, work(&files)));
                run.stage = Stage::ProfileWaiting(i);
                true
            }
            Stage::ProfileWaiting(i) => {
                if let Some(result) = self.check_results.remove(&i) {
                    match result {
                        Ok(()) => run.stage = Stage::Profile(i + 1),
                        Err(f) => {
                            let text = run.req.as_ref().map_or("Commit", |r| r.action_text());
                            run.dialog = Some(ask_commit_anyway(tree, &f, text));
                        }
                    }
                }
                if let Some((overlay, choice)) = &run.dialog {
                    match choice.get() {
                        Some(0) => {
                            tree.close_overlay(*overlay);
                            run.dialog = None;
                            run.stage = Stage::Profile(i + 1);
                        }
                        Some(_) => {
                            tree.close_overlay(*overlay);
                            self.end_checks(tree);
                            self.clear_checks_row(tree);
                            return false;
                        }
                        None if !tree.is_overlay(*overlay) => {
                            self.end_checks(tree);
                            self.clear_checks_row(tree);
                            return false;
                        }
                        None => {}
                    }
                }
                true
            }
            Stage::Analyzing => {
                if run.analyze {
                    // The files saved, as far as their servers know: a
                    // server that checks on saving (a build's warnings)
                    // checks them now. Then its work awaited: the
                    // problems asked for again once it's been idle a
                    // moment, and their answer.
                    let saved_at = *run.saved_at.get_or_insert_with(|| {
                        for e in &run.editors {
                            self.analysis.notify_saved(*e);
                        }
                        Instant::now()
                    });
                    let busy = run.editors.iter().any(|e| self.analysis.server_busy(*e));
                    if busy {
                        run.idle_since = None;
                        run.repulled = false;
                    } else if run.idle_since.is_none() {
                        run.idle_since = Some(Instant::now());
                    }
                    let quiet = saved_at.elapsed() >= CHECK_START
                        && run.idle_since.is_some_and(|t| t.elapsed() >= IDLE);
                    if quiet && !run.repulled {
                        for e in &run.editors {
                            self.analysis.repull_diagnostics(*e);
                        }
                        run.repulled = true;
                    }
                    let ready = quiet
                        && run.repulled
                        && run
                            .editors
                            .iter()
                            .all(|e| self.analysis.diagnostics_ready(*e).unwrap_or(true));
                    if !ready && waited < SERVER_WAIT {
                        self.wake_checks_later(tree);
                        return true;
                    }
                    run.found.analysis = self.analysis_found(run);
                }
                if run.todo {
                    self.show_progress(tree, "Running commit checks: Checking for TODO…");
                    let jobs: Vec<(PathBuf, todo::Comments)> = run
                        .files
                        .iter()
                        .map(|p| (p.clone(), self.todo_comments(p)))
                        .collect();
                    let (id, base) = (run.id, run.base.clone());
                    if let Some(root) = self.git.primary_root() {
                        self.git.spawn_repo(&root, move |repo| {
                            git::Done::TodoChecked(id, find_todos(repo, base.as_ref(), &jobs))
                        });
                    }
                    run.stage = Stage::TodoWaiting;
                    return true;
                }
                self.start_tests_check(tree, run)
            }
            Stage::TodoWaiting => {
                let Some(found) = self.todo_found.take() else {
                    return true;
                };
                run.found.todo = found;
                self.start_tests_check(tree, run)
            }
            Stage::Testing => {
                let name = run.tests.clone().unwrap_or_default();
                match self.run.exit_code(&name) {
                    None => {
                        self.wake_checks_later(tree);
                        return true;
                    }
                    Some(Some(0)) => {}
                    Some(Some(code)) => {
                        run.found.tests = Some(format!("Tests failed: {name} (exit code {code})"));
                    }
                    Some(None) => run.found.tests = Some(format!("Tests stopped: {name}")),
                }
                self.checks_finished(tree, run);
                false
            }
        }
    }

    /// Run Tests (S22): its configuration's name when it's on (and named).
    fn tests_check(&self) -> Option<String> {
        let s = &self.settings;
        let name = s.text("commit.check.tests_config");
        (s.bool("commit.check.tests") && !name.trim().is_empty()).then_some(name)
    }

    /// After the other advanced checks: Run Tests started, if it's on;
    /// else the checks are done. Returns whether they go on.
    fn start_tests_check(&mut self, tree: &mut WidgetTree, run: &mut CheckRun) -> bool {
        let Some(name) = run.tests.clone() else {
            self.checks_finished(tree, run);
            return false;
        };
        let runnable = self
            .run_configs
            .get(&name)
            .map(|c| self.run_configs.command(&self.root_dir, c));
        let problem = match runnable {
            None => Some(format!("Run Tests: no configuration named {name}")),
            Some(Err(e)) => Some(format!("Run Tests: {name} can't run: {e}")),
            Some(Ok(_)) => None,
        };
        if let Some(p) = problem {
            run.found.tests = Some(p);
            self.checks_finished(tree, run);
            return false;
        }
        self.show_progress(tree, &format!("Running commit checks: Running {name}…"));
        // Its last run's end forgotten: this one's is awaited.
        self.run.forget_exit(&name);
        self.rerun_configuration(&name);
        run.stage = Stage::Testing;
        true
    }

    /// While waiting on servers: look again shortly.
    fn wake_checks_later(&self, tree: &mut WidgetTree) {
        tree.invalidate_at(
            oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0),
            Instant::now() + Duration::from_millis(250),
        );
    }

    /// The files' errors and warnings, as their servers see them now
    /// (`CodeSmellInfo`: weak warnings and hints aren't counted).
    fn analysis_found(&self, run: &CheckRun) -> Vec<(PathBuf, Vec<Diagnostic>)> {
        run.files
            .iter()
            .map(|p| {
                let editor = run
                    .editors
                    .iter()
                    .find(|e| self.path_of_check(**e).as_deref() == Some(p.as_path()));
                let all: Vec<Diagnostic> = match editor {
                    Some(e) => self.analysis.diagnostics_of(*e).to_vec(),
                    None => self.analysis.checked_of(p).to_vec(),
                };
                let kept = all
                    .into_iter()
                    .filter(|d| matches!(d.severity, Severity::Error | Severity::Warning))
                    .collect();
                (p.clone(), kept)
            })
            .collect()
    }

    /// The file an editor of the checks shows (open or hidden).
    pub(crate) fn path_of_check(&self, editor: WidgetId) -> Option<PathBuf> {
        self.all_docs()
            .into_iter()
            .chain(self.check_docs.iter().cloned())
            .find(|(e, _)| *e == editor)
            .map(|(_, p)| p)
    }

    /// A file's comments, from its language (`.txt`: all text).
    fn todo_comments(&self, path: &Path) -> todo::Comments {
        let ext = crate::language::file_ext(path).unwrap_or_default();
        if ext.eq_ignore_ascii_case("txt") {
            return todo::Comments {
                plain: true,
                ..Default::default()
            };
        }
        self.comments
            .iter()
            .find(|c| c.extensions.iter().any(|x| x.eq_ignore_ascii_case(&ext)))
            .map(|c| todo::Comments {
                line: c.line.map(str::to_string),
                block: c.block.map(|(a, b)| (a.to_string(), b.to_string())),
                plain: false,
            })
            .unwrap_or_default()
    }

    /// Done: the commit, or what stopped it; after a commit, what it
    /// contains.
    fn checks_finished(&mut self, tree: &mut WidgetTree, run: &mut CheckRun) {
        self.close_check_docs(tree);
        let found = std::mem::take(&mut run.found);
        match run.req.take() {
            Some(req) if found.is_empty() => {
                self.clear_checks_row(tree);
                self.do_commit(tree, req);
            }
            Some(req) => {
                let mut lines = vec![format!("{} checks failed", req.action_text())];
                lines.extend(found.lines());
                let mut actions = Vec::new();
                let mut links = Vec::new();
                if found.analysis.iter().any(|(_, d)| !d.is_empty()) {
                    actions.push(RowAction::ReviewAnalysis);
                    links.push("Review code analysis".to_string());
                }
                if !found.todo.hits.is_empty() {
                    actions.push(RowAction::ReviewTodo);
                    links.push("Review TODO".to_string());
                }
                actions.push(RowAction::CommitAnyway);
                links.push(format!("{} Anyway", req.action_text()));
                self.commit.set_checks(
                    tree,
                    Some(&ChecksRow {
                        warning: true,
                        lines,
                        links,
                    }),
                );
                self.checks_shown = Some(Shown {
                    actions,
                    waiting: Some(req),
                    found,
                });
            }
            None if found.is_empty() => self.clear_checks_row(tree),
            None => {
                let mut lines = vec!["Commit contains problems".to_string()];
                lines.extend(found.lines());
                // Into the notifications too (the status bar's notice).
                self.notice = Some(format!(
                    "Commit contains problems: {}",
                    found.lines().join(", ")
                ));
                let mut actions = Vec::new();
                let mut links = Vec::new();
                if found.analysis.iter().any(|(_, d)| !d.is_empty()) {
                    actions.push(RowAction::ReviewAnalysis);
                    links.push("Review code analysis".to_string());
                }
                if !found.todo.hits.is_empty() {
                    actions.push(RowAction::ReviewTodo);
                    links.push("Review TODO".to_string());
                }
                actions.push(RowAction::Ignore);
                links.push("Ignore".to_string());
                self.commit.set_checks(
                    tree,
                    Some(&ChecksRow {
                        warning: true,
                        lines,
                        links,
                    }),
                );
                self.checks_shown = Some(Shown {
                    actions,
                    waiting: None,
                    found,
                });
            }
        }
    }

    /// The row's links, clicked.
    fn run_checks_row(&mut self, tree: &mut WidgetTree) {
        let clicked: Vec<usize> = std::mem::take(&mut self.check_links);
        for i in clicked {
            let Some(action) = self
                .checks_shown
                .as_ref()
                .and_then(|s| s.actions.get(i).copied())
            else {
                continue;
            };
            match action {
                RowAction::Stop => {
                    if let Some(run) = &self.check_run
                        && let Some((overlay, _)) = run.dialog
                    {
                        tree.close_overlay(overlay);
                    }
                    self.format_run = None;
                    self.end_checks(tree);
                    self.clear_checks_row(tree);
                }
                RowAction::CommitAnyway => {
                    if let Some(req) = self.checks_shown.take().and_then(|s| s.waiting) {
                        self.clear_checks_row(tree);
                        self.do_commit(tree, req);
                    }
                }
                RowAction::ReviewAnalysis => {
                    let found = self
                        .checks_shown
                        .as_ref()
                        .map(|s| s.found.analysis.clone())
                        .unwrap_or_default();
                    self.review_analysis(tree, found);
                }
                RowAction::ReviewTodo => {
                    let found = self
                        .checks_shown
                        .as_ref()
                        .map(|s| s.found.todo.clone())
                        .unwrap_or_default();
                    self.review_todo(tree, &found);
                }
                RowAction::Ignore => self.clear_checks_row(tree),
            }
        }
    }

    /// Review code analysis: the problems in the Problems window's Code
    /// Analysis tab.
    pub(crate) fn review_analysis(
        &mut self,
        tree: &mut WidgetTree,
        found: Vec<(PathBuf, Vec<Diagnostic>)>,
    ) {
        self.problems.show_analysis(found);
        self.show_tool_window(tree, &Action::new("toolwindow.problems"), true);
    }

    /// Review TODO: the items in the Find window, a tab titled as
    /// IntelliJ's ("For commit (time)").
    pub(crate) fn review_todo(&mut self, tree: &mut WidgetTree, found: &TodoFound) {
        let hits: Vec<usages::Usage> = found
            .hits
            .iter()
            .map(|h| usages::Usage {
                path: h.path.clone(),
                line: h.line,
                start: h.start,
                end: h.end,
            })
            .collect();
        let title = format!("TODO for commit ({})", time_now());
        // The files were saved for the commit: the disk has their text.
        let text_of = |p: &Path| -> Option<String> { std::fs::read_to_string(p).ok() };
        self.usages.show_titled(
            tree,
            usages::Kind::Occurrences,
            &title,
            hits,
            &self.root_dir.clone(),
            &text_of,
            true,
        );
        self.show_tool_window(tree, &usages::Usages::action(), true);
    }

    /// What the Push dialog says of the last commit's checks (IntelliJ's
    /// `post.commit.checks.*.push.dialog.notification.text`): still
    /// running, or the problems they found.
    pub(crate) fn push_checks_note(&self) -> Option<String> {
        if self.check_run.as_ref().is_some_and(|r| r.req.is_none()) {
            return Some("Commit checks are still in progress".into());
        }
        let shown = self.checks_shown.as_ref()?;
        (shown.waiting.is_none() && !shown.found.is_empty()).then(|| {
            format!(
                "Commit contains problems: {}",
                shown.found.lines().join(", ")
            )
        })
    }

    /// What's ticked of `files` only partly ticked (D-653).
    pub(crate) fn ticked_parts(
        &self,
        files: &[PathBuf],
    ) -> Vec<(PathBuf, crate::partial::Selection)> {
        let part = |f: &PathBuf| {
            let selection = self.partials.get(f)?.selection.borrow().clone();
            (!selection.is_empty()).then(|| (f.clone(), selection))
        };
        files.iter().filter_map(part).collect()
    }

    /// A partly ticked file's selection goes with its commit.
    pub(crate) fn forget_parts(&self, parts: &[(PathBuf, crate::partial::Selection)]) {
        for (p, sel) in parts {
            // A change committed from the gutter leaves the diff's
            // choices for the rest as they were.
            if sel.only.is_some() {
                continue;
            }
            if let Some(pc) = self.partials.get(p) {
                *pc.selection.borrow_mut() = Default::default();
                pc.version.set(pc.version.get() + 1);
            }
        }
    }

    /// The commit itself (`git commit`), off the UI thread.
    pub(crate) fn do_commit(&mut self, tree: &mut WidgetTree, req: CommitRequest) {
        // What's committed is what's on disk: save first.
        self.save_everything(tree);
        // Into the message history (`saveCommitMessage`).
        self.remember_message(&req.message);
        let title = match req.step {
            Some(step) => step.title(),
            None if req.push => "Commit and Push",
            None => "Commit",
        };
        if let Some(step) = req.step {
            self.step_started(step, Some(&req.message));
        }
        let mut options = self.commit_options_now(req.amend);
        options.amend_target = req.amend_target.clone();
        // Commit and Push (D-650): the commit, then the Push dialog as
        // the settings say (or the push).
        if req.push {
            self.push_after_commit = true;
        }
        let made = Arc::new(OnceLock::new());
        self.committing = Some(Committing {
            files: req.files.clone(),
            base: made.clone(),
        });
        self.forget_parts(&req.parts);
        let (files, message, parts, stage) = (req.files, req.message, req.parts, req.stage);
        let step = req.step;
        // Several Git roots (S16): each root's files committed there, with
        // the same message (and, Commit and Push, the other roots pushed
        // after; the primary's push is the Push dialog's).
        let primary = self.git.primary_root();
        let mut by_root: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        for f in &files {
            let root = self.git.root_of(f).or(primary.clone());
            let Some(root) = root else { continue };
            match by_root.iter_mut().find(|(r, _)| *r == root) {
                Some((_, v)) => v.push(f.clone()),
                None => by_root.push((root, vec![f.clone()])),
            }
        }
        // A new change may have no files.
        if step.is_some() {
            by_root = self.change_root().map(|r| (r, files)).into_iter().collect();
        }
        // No files (only the message amended): the primary's.
        if by_root.is_empty() {
            by_root.extend(primary.clone().map(|p| (p, Vec::new())));
        }
        let push = title == "Commit and Push";
        let has_primary = by_root.iter().any(|(r, _)| Some(r) == primary.as_ref());
        for (root, files) in by_root {
            let is_primary = Some(&root) == primary.as_ref();
            let (message, options, made) = (message.clone(), options.clone(), made.clone());
            let parts: Vec<_> = parts
                .iter()
                .filter(|(p, _)| files.contains(p))
                .cloned()
                .collect();
            self.git.run_repo(&root, title, move |repo| {
                let chosen = || match parts.is_empty() {
                    true => repo.commit(&files, &message, &options),
                    false => commit_partly(repo, &files, &parts, &message, &options),
                };
                // With the staging area, each root's index is committed.
                let commit = if let Some(step) = step {
                    change_view::finish(repo, step, &message, chosen)?
                } else if let Some(all) = stage {
                    let index = repo.index().ok_or(git::NO_INDEX)?;
                    index.commit(&message, &options, all)?
                } else {
                    chosen()?
                };
                // The checks read the primary root's old texts.
                if is_primary {
                    let _ = made.set(commit.before);
                } else if !has_primary {
                    let _ = made.set(None);
                }
                if push && !is_primary {
                    git::remote(repo)?.push_current()?;
                }
                Ok(commit.said.lines().next().unwrap_or("").to_string())
            });
        }
    }
}

/// A commit with files only partly ticked (D-653), off the UI thread.
fn commit_partly(
    repo: &dyn Repository,
    files: &[PathBuf],
    parts: &[(PathBuf, crate::partial::Selection)],
    message: &str,
    options: &CommitOptions,
) -> Result<Committed, String> {
    let partial = repo
        .partial()
        .ok_or("This version control system can't commit part of a file")?;
    let (whole, contents) = parts_to_commit(repo, files, parts)?;
    partial.commit_parts(&whole, &contents, message, options)
}

/// The files that go in whole, and those that go in partly.
type Parts = (Vec<PathBuf>, Vec<(PathBuf, Vec<u8>)>);

/// `files` as they go in: those only partly ticked with a text, the current
/// revision's with what's ticked of its changes, in the file's own line
/// ends; the rest whole. Off the UI thread.
pub(crate) fn parts_to_commit(
    repo: &dyn Repository,
    files: &[PathBuf],
    parts: &[(PathBuf, crate::partial::Selection)],
) -> Result<Parts, String> {
    let mut whole = Vec::new();
    let mut contents = Vec::new();
    for f in files {
        let Some((_, sel)) = parts.iter().find(|(p, _)| p == f) else {
            whole.push(f.clone());
            continue;
        };
        let head = git::current_text(repo, f).unwrap_or_default();
        let (now, format) =
            oxide_text::read_text(f).map_err(|e| format!("can't read {}: {e}", f.display()))?;
        let text = crate::partial::content(&head, &now, sel);
        if text == head {
            continue;
        }
        contents.push((f.clone(), oxide_text::encode(&text, &format)));
    }
    Ok((whole, contents))
}

/// A profile check failed (`RustfmtCheckinFactory.showErrorMessage`):
/// "⟨header⟩:\n⟨first line⟩\nWould you like to commit anyway?" with the
/// rest as details; ⟨Commit⟩ or Cancel.
fn ask_commit_anyway(
    tree: &mut WidgetTree,
    f: &CheckFailure,
    action: &str,
) -> (WidgetId, Rc<Cell<Option<usize>>>) {
    let mut lines = f.message.splitn(2, '\n');
    let first = lines.next().unwrap_or("").trim().to_string();
    let rest = lines.next().map(str::trim).filter(|r| !r.is_empty());
    let mut msg: Vec<String> = Vec::new();
    if let Some(h) = &f.header {
        msg.push(format!("{h}:"));
    }
    msg.push(first);
    msg.push("Would you like to commit anyway?".into());
    if let Some(r) = rest {
        msg.push(format!("Details\n{r}"));
    }
    let refs: Vec<&str> = msg.iter().map(String::as_str).collect();
    Dialog::show_with(tree, &f.title, &refs, None, &[action, "Cancel"], 0, 1)
}

/// Check TODO's work, off the UI thread: each file's items sorted
/// against `base`.
pub fn find_todos(
    repo: &dyn Repository,
    base: Option<&Revision>,
    jobs: &[(PathBuf, todo::Comments)],
) -> TodoFound {
    let mut out = TodoFound::default();
    for (path, comments) in jobs {
        let Ok((new, _)) = oxide_text::read_text(path) else {
            out.skipped += 1;
            continue;
        };
        let old = base.and_then(|at| git::text_at(repo, path, at));
        let sorted = todo::sort(old.as_deref(), &new, comments);
        let lines: Vec<&str> = new.split('\n').collect();
        let utf16 = |line: usize, byte: usize| -> u32 {
            lines
                .get(line)
                .map_or(0, |l| l[..byte.min(l.len())].encode_utf16().count() as u32)
        };
        for (items, added) in [(sorted.added, true), (sorted.in_changed, false)] {
            for t in items {
                out.hits.push(TodoHit {
                    path: path.clone(),
                    line: t.line as u32,
                    start: utf16(t.line, t.range.start),
                    end: utf16(t.line, t.range.end),
                    added,
                });
            }
        }
    }
    out.hits
        .sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    out
}

/// The local time, `HH:MM` (the TODO tab's title).
fn time_now() -> String {
    let utc = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let secs = (utc + i64::from(oxide_ui::local_utc_offset())).rem_euclid(86_400);
    format!("{:02}:{:02}", secs / 3600, (secs % 3600) / 60)
}
