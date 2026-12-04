//! Local History beyond one file (D-815 to D-817): a folder's, the
//! project's or several files' history (`history_window`), what a
//! deletion and changes on disk keep, labels, and reverting a change.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use oxide_editor::EditorView;
use oxide_ui::kit::WidgetTree;

use crate::Workbench;
use crate::history::{self, Blobs, Change, Kind, ReadText, Restore};
use crate::history_window::{FolderHistory, Outcome};

/// Recent Changes lists this many.
const RECENT: usize = 30;

/// Recent Changes' action (⌥⇧C, S23).
pub const RECENT_CHANGES: oxide_ui::kit::Action =
    oxide_ui::kit::Action::new("localHistory.recentChanges");

impl Workbench {
    /// How many days Local History keeps (0: it's off; D-816).
    pub(crate) fn history_days(&self) -> u64 {
        self.settings.int(history::DAYS_KEY).max(0) as u64
    }

    /// Local History is on (its retention isn't 0).
    pub(crate) fn history_on(&self) -> bool {
        self.history_days() > 0
    }

    /// Show History on folders, the project or several files (D-815).
    pub(crate) fn show_folder_history(&mut self, tree: &mut WidgetTree, scope: Vec<PathBuf>) {
        if let Some(open) = self.folder_history.take() {
            tree.close_overlay(open.overlay);
        }
        let root = self.root_dir.clone();
        self.folder_history = Some(FolderHistory::show(tree, &self.history, &root, scope));
    }

    /// Recent Changes (⌥⇧C, S23, IntelliJ's): the project's latest
    /// changes in a popup; the one chosen opens in the project's Local
    /// History.
    pub(crate) fn show_recent_changes(&mut self, tree: &mut WidgetTree) {
        if !self.history_on() {
            self.notice = Some("Local History is off (Advanced Settings ▸ IDE)".into());
            return;
        }
        // What's open is kept first, as Show History does.
        self.save_all(tree);
        self.run_history(tree);
        let root = self.root_dir.clone();
        let changes: Vec<Change> = self
            .history
            .changes(std::slice::from_ref(&root))
            .into_iter()
            .take(RECENT)
            .collect();
        if changes.is_empty() {
            self.notice = Some("No recent changes".into());
            return;
        }
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |t| t.as_secs() as i64);
        let offset = oxide_ui::local_utc_offset();
        let entries: Vec<oxide_ui::kit::widgets::MenuEntry> = changes
            .iter()
            .enumerate()
            .map(|(i, c)| {
                oxide_ui::kit::widgets::MenuEntry::Item(oxide_ui::kit::widgets::MenuRow::new(
                    crate::history_window::change_text(c, offset, now),
                    i,
                ))
            })
            .collect();
        let frame = tree
            .root()
            .map_or(oxide_render::Rect::new(0.0, 0.0, 1200.0, 800.0), |r| {
                tree.frame(r)
            });
        let at = (frame.x + frame.w / 2.0 - 220.0, frame.y + 90.0);
        let chosen: std::rc::Rc<std::cell::Cell<Option<usize>>> = Default::default();
        let menu = oxide_ui::kit::widgets::ContextMenu::show(tree, entries, at, chosen.clone());
        self.recent_changes = Some((menu, chosen, changes));
    }

    /// Each frame: Recent Changes' choice.
    pub(crate) fn run_recent_changes(&mut self, tree: &mut WidgetTree) {
        let Some((menu, chosen, changes)) = self.recent_changes.take() else {
            return;
        };
        match chosen.get() {
            Some(i) => {
                tree.close_overlay(menu);
                if let Some(c) = changes.get(i) {
                    let root = self.root_dir.clone();
                    self.show_folder_history(tree, vec![root]);
                    if let Some(w) = self.folder_history.as_mut() {
                        w.select_at(tree, c.at);
                    }
                }
            }
            None if tree.is_overlay(menu) => self.recent_changes = Some((menu, chosen, changes)),
            None => {}
        }
    }

    /// Put Label… (D-817): its name asked.
    pub(crate) fn ask_label(&mut self, tree: &mut WidgetTree) {
        if !self.history_on() {
            self.notice = Some("Local History is off (Advanced Settings ▸ IDE)".into());
            return;
        }
        self.label_dialog = Some(crate::history_dialogs::TextDialog::show(
            tree,
            "Put Label",
            "Label name:",
            "",
            None,
            "OK",
        ));
    }

    /// Each frame: the folder history's and Put Label's answers.
    pub(crate) fn run_folder_history(&mut self, tree: &mut WidgetTree) {
        if let Some(d) = &mut self.label_dialog
            && let Some(answer) = d.sync(tree)
        {
            self.label_dialog = None;
            if let Some((name, _)) = answer {
                // What's open is kept first, so the label marks it.
                self.save_all(tree);
                self.run_history(tree);
                let root = self.root_dir.clone();
                self.history.put_label(&root, &name);
                self.notice = Some(format!("Label '{name}' put"));
            }
        }
        let Some(w) = &mut self.folder_history else {
            return;
        };
        let Some(outcome) = w.sync(tree, &self.history) else {
            return;
        };
        self.folder_history = None;
        match outcome {
            Outcome::Closed => {}
            // Create Patch… (S19): saved where you choose.
            Outcome::Patch(text) if text.is_empty() => {
                self.notice = Some("No changes for a patch".into());
            }
            Outcome::Patch(text) => self.save_patch = Some((text, "local-history.patch".into())),
            Outcome::Diff {
                path,
                before,
                after,
                titles,
            } => {
                self.open_diff_texts(
                    tree,
                    &path,
                    before.unwrap_or_default(),
                    after.unwrap_or_default(),
                    &titles.0,
                    &titles.1,
                );
            }
            Outcome::Revert {
                change,
                scope,
                only,
                what,
            } => self.apply_restore(tree, &change, &scope, only.as_deref(), &what),
        }
    }

    /// Revert to before `change` (D-815) for the files in `scope` (`only`:
    /// Revert Selection). What's open is saved first and the plan made
    /// after (D-847), so unsaved edits are in it, as IntelliJ's. A closed
    /// file whose text on disk the history hasn't kept (changed by another
    /// program, or a new file where a deleted one was) is kept first, as
    /// its own "External change" (D-842), so nothing the revert overwrites
    /// is lost. Then: an open file's editor takes the text (one undo step)
    /// and is saved; others are written (their folders made); files that
    /// didn't exist go to the Trash. Local History keeps the result as one
    /// change, "Revert to …", the files it deletes included.
    pub(crate) fn apply_restore(
        &mut self,
        tree: &mut WidgetTree,
        change: &Change,
        scope: &[PathBuf],
        only: Option<&[PathBuf]>,
        what: &str,
    ) {
        // What's open is kept as it is now first.
        self.save_all(tree);
        self.run_history(tree);
        let plan = self.history.revert_plan(change, scope, only);
        if plan.is_empty() {
            self.notice = Some("Nothing to revert".into());
            return;
        }
        let docs = self.all_docs();
        let open = |p: &Path| docs.iter().any(|(_, d)| d == p);
        let blobs = self.history.blobs();
        for step in &plan {
            let path = match step {
                Restore::Write(p, _) | Restore::Delete(p) => p,
            };
            if !open(path) && path.is_file() {
                let known = self
                    .history
                    .latest(path)
                    .filter(|r| r.kind == Kind::Content)
                    .map(|r| r.hash);
                if let Some(read) = blobs.read(path, known) {
                    self.history.record_read(read, "External change");
                }
            }
        }
        let label = format!("Revert to {what}");
        let mut failed = Vec::new();
        let mut done = 0;
        self.history.pin();
        for step in plan {
            match step {
                Restore::Write(path, text) => {
                    let editor = docs.iter().find(|(_, p)| *p == path).map(|(e, _)| *e);
                    match editor {
                        Some(e) => {
                            if let Some(v) = tree.get_mut_quiet::<EditorView>(e) {
                                let len = v.buffer.len_chars();
                                let caret = v.buffer.caret().min(text.chars().count());
                                v.buffer.apply_edits(vec![(0..len, text.clone())], caret);
                                let f = tree.frame(e);
                                tree.invalidate(f);
                            }
                            self.save_editor(tree, e);
                        }
                        None => {
                            if let Err(e) = write_restored(&path, &text) {
                                failed.push(format!("{}: {e}", path.display()));
                                continue;
                            }
                        }
                    }
                    self.history.record(&path, &text, &label);
                    done += 1;
                }
                Restore::Delete(path) => {
                    if !path.exists() {
                        continue;
                    }
                    // In the revert's change, under its label (D-847).
                    if self.delete_now(tree, &path, &label) {
                        done += 1;
                    }
                }
            }
        }
        self.history.unpin();
        self.notice = Some(if failed.is_empty() {
            format!(
                "Reverted {done} file{} to {what}",
                if done == 1 { "" } else { "s" }
            )
        } else {
            format!("Couldn't revert {}", failed.join("; "))
        });
    }

    /// Delete `path` now (D-244, D-815): its tabs closed (saved), its
    /// texts kept in Local History (`label`), then the Trash, then its
    /// deletion recorded, only if the Trash took it (D-847). For the
    /// deletions other operations make (a revert's, an agent's, a clash
    /// replaced), which go on once it's gone; the Project view's Delete
    /// reads off the UI thread ([`delete_paths`](Self::delete_paths)).
    /// Whether it's gone.
    pub(crate) fn delete_now(&mut self, tree: &mut WidgetTree, path: &Path, label: &str) -> bool {
        self.close_docs_under(tree, path);
        let paths = vec![path.to_path_buf()];
        let read = self.history_on().then(|| {
            let job = self.delete_job(&paths);
            job()
        });
        self.finish_delete(&paths, read, label);
        !path.exists()
    }

    /// The Project view's Delete (D-244, D-844): the tabs of what goes are
    /// closed (saved), then the texts of its files are read and kept on a
    /// worker, and only then do they go to the Trash and their deletion is
    /// recorded (on a wake). Excluded folders aren't read, files Local
    /// History already knows and source-sized ones first, and the notice
    /// says what wasn't kept.
    pub(crate) fn delete_paths(&mut self, tree: &mut WidgetTree, paths: Vec<PathBuf>) {
        for p in &paths {
            self.close_docs_under(tree, p);
        }
        if !self.history_on() {
            self.finish_delete(&paths, None, "Deleting");
            return;
        }
        let job = self.delete_job(&paths);
        self.history_job(move || Done::Delete(paths, Box::new(job())));
    }

    /// What reading `paths`' files for their deletion takes, to run here or
    /// on a worker.
    fn delete_job(&self, paths: &[PathBuf]) -> impl FnOnce() -> DeleteRead + Send + 'static {
        let known: HashSet<PathBuf> = paths
            .iter()
            .flat_map(|p| self.history.live_under(p))
            .collect();
        let (paths, root, excluded) =
            (paths.to_vec(), self.root_dir.clone(), self.excluded.clone());
        let blobs = self.history.blobs();
        move || read_for_delete(&paths, &root, &excluded, &known, &blobs)
    }

    /// `paths` read (or not: Local History off): their texts kept, then
    /// each to the Trash, and the deletion of its files recorded once it's
    /// gone; the notice says what failed or wasn't kept.
    fn finish_delete(&mut self, paths: &[PathBuf], read: Option<DeleteRead>, label: &str) {
        self.history.pin();
        if let Some(r) = &read {
            self.history.record_reads(r.kept.clone(), label);
        }
        let mut failed = Vec::new();
        for p in paths {
            if !self.trash(p) {
                failed.push(
                    p.file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
                );
                continue;
            }
            if let Some(r) = &read {
                let mut gone: Vec<PathBuf> = r
                    .files
                    .iter()
                    .filter(|f| f.starts_with(p))
                    .cloned()
                    .collect();
                for f in self.history.live_under(p) {
                    if !gone.contains(&f) {
                        gone.push(f);
                    }
                }
                for f in &gone {
                    self.history.deleted(f, label);
                }
            }
        }
        self.history.unpin();
        if !failed.is_empty() {
            self.notice = Some(format!("Couldn't move {} to the Trash", failed.join(", ")));
        } else if let Some(r) = read.filter(|r| r.left_out > 0 || r.excluded > 0) {
            let mut not = Vec::new();
            if r.excluded > 0 {
                not.push(plural(r.excluded, "excluded folder"));
            }
            if r.left_out > 0 {
                not.push(format!("{} past its limits", plural(r.left_out, "file")));
            }
            self.notice = Some(format!(
                "Deleted. Local History kept {} but not {}",
                plural(r.kept.len(), "file"),
                not.join(" or ")
            ));
        }
    }

    /// Move `path` to the Trash; tests delete it instead (never the real
    /// Trash), or fail as asked.
    fn trash(&self, path: &Path) -> bool {
        if cfg!(test) {
            if self.history_jobs.fail_trash {
                return false;
            }
            let _ = if path.is_dir() {
                std::fs::remove_dir_all(path)
            } else {
                std::fs::remove_file(path)
            };
            return !path.exists();
        }
        oxide_ui::move_to_trash(path)
    }

    /// Changes on disk Local History knows of (D-815): a file it has kept
    /// that's gone is marked deleted ("External deletion"); one that
    /// changed while not open has its new text kept ("External change").
    /// The UI thread only picks the files the history knows (by its index,
    /// D-848); checking, reading and hashing them and writing their texts
    /// is a worker's, the results recorded on a wake.
    pub(crate) fn history_watch(&mut self, paths: &[PathBuf]) {
        if !self.history_on() {
            return;
        }
        let mut known: Vec<(PathBuf, Option<u64>)> = Vec::new();
        let mut unknown: HashSet<&Path> = HashSet::new();
        for p in paths {
            match self.history.latest(p) {
                Some(r) => known.push((p.clone(), (r.kind == Kind::Content).then_some(r.hash))),
                None => {
                    unknown.insert(p);
                }
            }
        }
        // A folder gone: the files under it the history has, not deleted.
        if !unknown.is_empty() {
            for (f, r) in self.history.files() {
                if r.kind == Kind::Content && f.ancestors().skip(1).any(|a| unknown.contains(a)) {
                    known.push((f.to_path_buf(), Some(r.hash)));
                }
            }
        }
        if known.is_empty() {
            return;
        }
        let blobs = self.history.blobs();
        self.history_job(move || {
            let mut gone = Vec::new();
            let mut changed = Vec::new();
            for (p, hash) in known {
                if !p.exists() {
                    gone.push(p);
                } else if let Some(r) = blobs.read(&p, hash) {
                    changed.push(r);
                }
            }
            Done::Watch { gone, changed }
        });
    }

    /// Run `job` on a worker, its result applied on a wake; without a
    /// waker (tests, snapshots), here and now.
    fn history_job(&mut self, job: impl FnOnce() -> Done + Send + 'static) {
        let threaded = self.history_jobs.threaded || self.waker.is_some();
        if !threaded {
            let done = job();
            self.apply_history_done(done);
            return;
        }
        let tx = self.history_jobs.channel().0.clone();
        let waker = self.waker.clone();
        self.history_jobs.busy += 1;
        let _ = std::thread::Builder::new()
            .name("local-history".into())
            .spawn(move || {
                let _ = tx.send(job());
                if let Some(w) = waker {
                    w.wake();
                }
            });
    }

    /// On a wake: the workers' results recorded (D-844, D-848).
    pub(crate) fn run_history_jobs(&mut self) {
        if self.history_jobs.busy == 0 {
            return;
        }
        let done: Vec<Done> = self.history_jobs.channel().1.try_iter().collect();
        for d in done {
            self.history_jobs.busy -= 1;
            self.apply_history_done(d);
        }
    }

    /// Wait for the workers and record their results (tests); how long
    /// recording took (the UI thread's part).
    #[cfg(test)]
    pub(crate) fn wait_history_jobs_for_tests(&mut self) -> std::time::Duration {
        let mut spent = std::time::Duration::ZERO;
        while self.history_jobs.busy > 0 {
            let d = self.history_jobs.channel().1.recv().expect("a worker");
            self.history_jobs.busy -= 1;
            let t = std::time::Instant::now();
            self.apply_history_done(d);
            spent += t.elapsed();
        }
        spent
    }

    fn apply_history_done(&mut self, done: Done) {
        match done {
            Done::Watch { gone, changed } => {
                let open: HashSet<PathBuf> = self.all_docs().into_iter().map(|(_, p)| p).collect();
                self.history.pin();
                for p in gone {
                    self.history.deleted(&p, "External deletion");
                }
                let changed = changed
                    .into_iter()
                    .filter(|r| !open.contains(&r.path))
                    .collect();
                self.history.record_reads(changed, "External change");
                self.history.unpin();
            }
            Done::Delete(paths, read) => self.finish_delete(&paths, Some(*read), "Deleting"),
        }
    }
}

/// Local History's work off the UI thread (D-844, D-848): its results'
/// channel, how many are out, and switches for tests.
#[derive(Default)]
pub(crate) struct HistoryJobs {
    channel: Option<(Sender<Done>, Receiver<Done>)>,
    busy: usize,
    /// On a worker even without a waker (tests measuring it).
    pub threaded: bool,
    /// The Trash fails (tests).
    pub fail_trash: bool,
}

impl HistoryJobs {
    fn channel(&mut self) -> &(Sender<Done>, Receiver<Done>) {
        self.channel.get_or_insert_with(channel)
    }
}

/// A worker's result.
pub(crate) enum Done {
    /// Files the history knows that went, and texts changed.
    Watch {
        gone: Vec<PathBuf>,
        changed: Vec<ReadText>,
    },
    /// Paths to delete, their files read.
    Delete(Vec<PathBuf>, Box<DeleteRead>),
}

/// What a deletion read (D-844): the texts kept, every file found (each
/// is marked deleted), and how many files and excluded folders weren't
/// kept.
#[derive(Debug, Default)]
pub(crate) struct DeleteRead {
    kept: Vec<ReadText>,
    files: Vec<PathBuf>,
    left_out: usize,
    excluded: usize,
}

/// A file this size or smaller is source-sized: kept before bigger ones.
const SOURCE_SIZE: u64 = 256 << 10;
/// At most this many files are looked at under what's deleted.
const MAX_WALK: usize = 100_000;

/// Read the files under `paths` for their deletion (D-844): excluded
/// folders (`excluded`, the project's rules, from `root`) skipped; then
/// the files the history already knows, then source-sized ones, smallest
/// first, until [`history::MAX_DELETED_FILES`] files or
/// [`history::MAX_DELETED_BYTES`] bytes.
fn read_for_delete(
    paths: &[PathBuf],
    root: &Path,
    excluded: &[String],
    known: &HashSet<PathBuf>,
    blobs: &Blobs,
) -> DeleteRead {
    let mut found = Found::default();
    for p in paths {
        collect_files(p, root, excluded, &mut found);
    }
    let (chosen, left_out) = pick(
        &found.files,
        known,
        history::MAX_DELETED_FILES,
        history::MAX_DELETED_BYTES as u64,
    );
    let kept = chosen.iter().filter_map(|p| blobs.read(p, None)).collect();
    DeleteRead {
        kept,
        files: found.files.into_iter().map(|(p, _)| p).collect(),
        left_out: left_out + found.more,
        excluded: found.excluded,
    }
}

/// The files to keep of `files` (with their sizes), and how many weren't:
/// known ones first, then source-sized, smaller first; none over
/// [`history::MAX_TEXT`].
fn pick(
    files: &[(PathBuf, u64)],
    known: &HashSet<PathBuf>,
    max_files: usize,
    max_bytes: u64,
) -> (Vec<PathBuf>, usize) {
    let mut order: Vec<&(PathBuf, u64)> = files.iter().collect();
    order.sort_by_key(|(p, len)| (!known.contains(p), *len > SOURCE_SIZE, *len, p.clone()));
    let mut out = Vec::new();
    let (mut bytes, mut left) = (0u64, 0usize);
    for (p, len) in order {
        if *len as usize > history::MAX_TEXT || out.len() >= max_files || bytes + len > max_bytes {
            left += 1;
            continue;
        }
        bytes += len;
        out.push(p.clone());
    }
    (out, left)
}

/// Files found under what's deleted, with their sizes; excluded folders
/// skipped (counted); files past [`MAX_WALK`] not looked at.
#[derive(Default)]
struct Found {
    files: Vec<(PathBuf, u64)>,
    excluded: usize,
    more: usize,
}

/// The files at or under `path`, not following links nor going into
/// excluded folders.
fn collect_files(path: &Path, root: &Path, excluded: &[String], out: &mut Found) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    let rel = path
        .strip_prefix(root)
        .ok()
        .map(|r| r.to_string_lossy().replace('\\', "/"))
        .filter(|r| !r.is_empty());
    let skipped = rel
        .as_deref()
        .is_some_and(|r| oxide_index::is_excluded(r, excluded));
    if meta.is_file() {
        if skipped {
            return;
        }
        if out.files.len() < MAX_WALK {
            out.files.push((path.to_path_buf(), meta.len()));
        } else {
            out.more += 1;
        }
        return;
    }
    if !meta.is_dir() {
        return;
    }
    if skipped {
        out.excluded += 1;
        return;
    }
    let Ok(rd) = std::fs::read_dir(path) else {
        return;
    };
    for e in rd.flatten() {
        collect_files(&e.path(), root, excluded, out);
    }
}

fn plural(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// Write a restored file: in its own format if it's there, else UTF-8
/// with `\n`; its folders made.
fn write_restored(path: &Path, text: &str) -> std::io::Result<()> {
    let format = oxide_text::read_text(path)
        .map(|(_, f)| f)
        .unwrap_or_default();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, oxide_text::encode(text, &format))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;

    fn bench(name: &str) -> (WidgetTree, Workbench, PathBuf) {
        let dir = std::env::temp_dir().join(format!("oxide-lh-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/a.txt"), "one\ntwo words\n").unwrap();
        let mut tree = WidgetTree::new();
        let wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        (tree, wb, dir)
    }

    fn labels(wb: &Workbench, scope: &[PathBuf]) -> Vec<String> {
        wb.history
            .changes(scope)
            .iter()
            .map(|c| c.label.clone())
            .collect()
    }

    /// Revert keeps what it overwrites (D-842): a closed file edited by
    /// another program since its last revision, and a new file at a
    /// deleted file's path, are kept as an "External change" first, so
    /// reverting the revert gets them back.
    #[test]
    fn revert_keeps_the_text_it_overwrites() {
        let (mut tree, mut wb, dir) = bench("revert-keeps");
        let a = dir.join("src/a.txt");
        let scope = vec![dir.clone()];
        wb.history.clock = Some(100);
        wb.history.record(&a, "v1\n", "Opened");
        wb.history.clock = Some(200);
        wb.history.record(&a, "v2\n", "Saved");
        // Edited in another editor while OxIDE wasn't looking.
        std::fs::write(&a, "vim edit\n").unwrap();
        let saved = wb.history.changes(&scope)[0].clone();
        wb.history.clock = Some(300);
        wb.apply_restore(&mut tree, &saved, &scope, None, "before 'Saved'");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "v1\n");
        assert_eq!(
            labels(&wb, &scope),
            ["Revert to before 'Saved'", "External change", "Saved"]
        );
        // Reverting the revert: the other editor's text is back.
        let revert = wb.history.changes(&scope)[0].clone();
        wb.history.clock = Some(400);
        wb.apply_restore(&mut tree, &revert, &scope, None, "before the revert");
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "vim edit\n");
        // A new, unrelated file where a deleted one was: kept before the
        // deleted one's text replaces it.
        let b = dir.join("src/b.txt");
        wb.history.clock = Some(500);
        wb.history.record(&b, "old b\n", "Opened");
        wb.history.clock = Some(600);
        wb.history.deleted(&b, "Deleting");
        std::fs::write(&b, "unrelated\n").unwrap();
        let deletion = wb.history.changes(&scope)[0].clone();
        assert_eq!(deletion.label, "Deleting");
        wb.history.clock = Some(700);
        let only = [b.clone()];
        wb.apply_restore(
            &mut tree,
            &deletion,
            &scope,
            Some(&only),
            "before 'Deleting'",
        );
        assert_eq!(std::fs::read_to_string(&b).unwrap(), "old b\n");
        let texts: Vec<String> = wb
            .history
            .revisions(&b)
            .iter()
            .filter_map(|r| wb.history.text(r))
            .collect();
        assert!(texts.contains(&"unrelated\n".to_string()), "{texts:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A revert that deletes a file is one change, its deletion under the
    /// revert's label (D-847: pins nest), so reverting it brings the file
    /// back; a Trash that fails leaves no deletion recorded.
    #[test]
    fn a_reverts_deletions_are_its_change_and_a_failed_trash_marks_none() {
        let (mut tree, mut wb, dir) = bench("revert-deletes");
        let c = dir.join("src/c.txt");
        let scope = vec![dir.clone()];
        wb.history.clock = Some(100);
        wb.history.record(&c, "c1\n", "Opened");
        wb.history.clock = Some(150);
        wb.history.deleted(&c, "Deleting");
        wb.history.clock = Some(200);
        std::fs::write(&c, "c2\n").unwrap();
        wb.history.record(&c, "c2\n", "Saved");
        let added = wb.history.changes(&scope)[0].clone();
        assert_eq!(added.entries[0].status(), 'A');
        wb.history.clock = Some(300);
        wb.apply_restore(&mut tree, &added, &scope, None, "before 'Saved'");
        assert!(!c.exists());
        let changes = wb.history.changes(&scope);
        assert_eq!(changes[0].label, "Revert to before 'Saved'", "{changes:?}");
        assert_eq!(changes[0].entries.len(), 1);
        assert_eq!(changes[0].entries[0].status(), 'D');
        assert_eq!(changes[1].label, "Saved", "no change of its own");
        wb.history.clock = Some(400);
        wb.apply_restore(&mut tree, &changes[0], &scope, None, "before the revert");
        assert_eq!(std::fs::read_to_string(&c).unwrap(), "c2\n");
        // The Trash fails: the file stays, and so does its history.
        wb.history_jobs.fail_trash = true;
        wb.delete_paths(&mut tree, vec![c.clone()]);
        assert!(c.exists());
        assert_eq!(wb.history.latest(&c).map(|r| r.kind), Some(Kind::Content));
        assert_eq!(
            wb.notice.as_deref(),
            Some("Couldn't move c.txt to the Trash")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Recent Changes (S23): the project's changes, newest first, in a
    /// popup; the one chosen selected in the project's Local History.
    #[test]
    fn recent_changes_open_the_one_chosen() {
        let (mut tree, mut wb, dir) = bench("recent");
        let (a, b) = (dir.join("a.txt"), dir.join("b.txt"));
        // Their first texts, then three changes.
        wb.history.record(&a, "zero", "Opened");
        wb.history.record(&b, "zero", "Opened");
        wb.history.record(&a, "one", "Saved");
        wb.history.record(&b, "two", "Agent's edit");
        wb.history.record(&a, "three", "External change");
        wb.show_recent_changes(&mut tree);
        let (menu, chosen, changes) = wb.recent_changes.clone().expect("a popup");
        assert!(tree.is_overlay(menu));
        let labels: Vec<&str> = changes.iter().map(|c| c.label.as_str()).collect();
        assert_eq!(labels[..3], ["External change", "Agent's edit", "Saved"]);
        chosen.set(Some(1));
        wb.run_recent_changes(&mut tree);
        assert!(!tree.is_overlay(menu));
        let w = wb.folder_history.as_ref().expect("Local History open");
        assert_eq!(w.scope, vec![wb.root_dir.clone()]);
        assert_eq!(w.selected_at(), Some(changes[1].at));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Delete reads off the UI thread, then trashes (D-844): excluded
    /// folders aren't read (they'd have used the budget first, being
    /// earlier in the alphabet), files past the limits aren't either, and
    /// the notice says so.
    #[test]
    fn delete_keeps_texts_on_a_worker_skipping_excluded_folders() {
        let (mut tree, mut wb, dir) = bench("delete");
        let src = dir.join("src");
        std::fs::create_dir_all(src.join("node_modules/x")).unwrap();
        for i in 0..5 {
            std::fs::write(src.join(format!("node_modules/x/{i}.js")), "x").unwrap();
        }
        std::fs::write(src.join("z.rs"), "fn main() {}\n").unwrap();
        std::fs::write(src.join("big.txt"), "x".repeat(history::MAX_TEXT + 1)).unwrap();
        wb.excluded = vec!["node_modules".into()];
        wb.history_jobs.threaded = true;
        wb.delete_paths(&mut tree, vec![src.clone()]);
        assert!(src.exists(), "not in the Trash before its texts are kept");
        wb.wait_history_jobs_for_tests();
        assert!(!src.exists());
        let z = src.join("z.rs");
        assert_eq!(
            wb.history.text(&wb.history.revisions(&z)[0]).as_deref(),
            Some("fn main() {}\n")
        );
        assert_eq!(wb.history.latest(&z).map(|r| r.kind), Some(Kind::Deleted));
        assert!(
            wb.history
                .latest(&src.join("node_modules/x/0.js"))
                .is_none()
        );
        assert_eq!(
            wb.notice.as_deref(),
            Some(
                "Deleted. Local History kept 2 files but not 1 excluded folder or 1 file past its limits"
            )
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Files Local History knows come first, then source-sized ones,
    /// smaller first, within the limits (D-844).
    #[test]
    fn known_and_small_files_are_kept_first() {
        let f = |n: &str, len: u64| (PathBuf::from(n), len);
        let files = [
            f("/p/a_big", SOURCE_SIZE + 1),
            f("/p/b", 10),
            f("/p/c_known", 500),
            f("/p/d", 5),
        ];
        let known: HashSet<PathBuf> = [PathBuf::from("/p/c_known")].into();
        let (kept, left) = pick(&files, &known, 3, u64::MAX);
        assert_eq!(
            kept,
            [
                PathBuf::from("/p/c_known"),
                PathBuf::from("/p/d"),
                PathBuf::from("/p/b")
            ]
        );
        assert_eq!(left, 1);
        let (kept, left) = pick(&files, &known, 10, 510);
        assert_eq!(kept.len(), 2, "500 + 5 bytes, then over");
        assert_eq!(left, 2);
    }

    /// Revert saves first and plans after (D-847): an unsaved edit to a
    /// file is reverted too, as IntelliJ's.
    #[test]
    fn revert_plans_after_saving_unsaved_edits() {
        let (mut tree, mut wb, dir) = bench("revert-unsaved");
        let a = dir.join("src/a.txt");
        wb.open(&mut tree, &a).unwrap();
        wb.history.clock = Some(100);
        wb.run_history(&mut tree);
        wb.history.clock = Some(200);
        wb.history.put_label(&dir, "Clean");
        let editor = wb.editors.active().unwrap().editor;
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
            let n = e.buffer.len_chars();
            e.buffer
                .apply_edits(vec![(0..n, "edited\n".to_string())], 0);
        }
        wb.history.clock = Some(300);
        wb.show_folder_history(&mut tree, vec![dir.join("src")]);
        let w = wb.folder_history.as_mut().unwrap();
        w.press_for_tests(&mut tree, 0, None, "Revert");
        wb.run_folder_history(&mut tree);
        let text = tree
            .get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .text();
        assert_eq!(text, "one\ntwo words\n", "{:?}", wb.notice);
        assert_eq!(std::fs::read_to_string(&a).unwrap(), "one\ntwo words\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Searching the window's revisions' text, and Create Patch… for a
    /// change (S19).
    #[test]
    fn history_is_searched_and_made_a_patch() {
        let (mut tree, mut wb, dir) = bench("search-patch");
        let a = dir.join("src/a.txt");
        let b = dir.join("src/b.txt");
        // (Each file's first text is where its history starts.)
        wb.history.clock = Some(100);
        wb.history.record(&a, "one\n", "Opened");
        wb.history.record(&b, "apple\n", "Opened");
        wb.history.clock = Some(200);
        wb.history.record(&a, "one\ntwo\n", "Saved a");
        wb.history.clock = Some(300);
        wb.history.record(&b, "apple pie\n", "Saved b");
        wb.history.clock = Some(400);
        wb.history.record(&a, "one\nTWO\n", "Saved");
        wb.history.clock = Some(500);
        wb.show_folder_history(&mut tree, vec![dir.join("src")]);
        let w = wb.folder_history.as_mut().unwrap();
        assert_eq!(w.rows_for_tests(&mut tree).0.len(), 3);
        // The text of a revision either side of a change.
        w.press_for_tests(&mut tree, 0, None, "search:APPLE");
        wb.run_folder_history(&mut tree);
        let w = wb.folder_history.as_mut().unwrap();
        let (changes, _) = w.rows_for_tests(&mut tree);
        assert_eq!(changes.len(), 1, "{changes:?}");
        assert!(changes[0].contains("Saved b"), "{changes:?}");
        w.press_for_tests(&mut tree, 0, None, "search:");
        wb.run_folder_history(&mut tree);
        let w = wb.folder_history.as_mut().unwrap();
        assert_eq!(w.rows_for_tests(&mut tree).0.len(), 3);
        // The newest change as a patch, to save.
        w.press_for_tests(&mut tree, 0, None, "Create Patch…");
        wb.run_folder_history(&mut tree);
        let (patch, name) = wb.save_patch.take().expect("a patch");
        assert_eq!(name, "local-history.patch");
        assert!(
            patch.contains("--- a/src/a.txt") && patch.contains("+TWO"),
            "{patch}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The watcher's batch (a `git checkout` of thousands of files) is
    /// read on a worker (D-848): the UI thread only picks the files the
    /// history knows. Prints both times.
    #[test]
    fn a_watchers_batch_is_read_off_the_ui_thread() {
        let (_tree, mut wb, dir) = bench("watch");
        let store = dir.with_file_name(format!("oxide-lh-watch-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&store);
        wb.history = History::open_keeping(Some(store.clone()), 5);
        let n = 3_000;
        let many = dir.join("many");
        std::fs::create_dir_all(&many).unwrap();
        let body = "fn f() { let x = 1; }\n".repeat(100);
        let paths: Vec<PathBuf> = (0..n).map(|i| many.join(format!("f{i}.rs"))).collect();
        for p in &paths {
            std::fs::write(p, &body).unwrap();
            wb.history.record(p, &body, "Opened");
        }
        let change = |round: usize| {
            for (i, p) in paths.iter().enumerate() {
                std::fs::write(p, format!("{body}// {round} {i}\n")).unwrap();
            }
        };
        // All of it here (as before: no waker, no worker).
        change(1);
        let t = std::time::Instant::now();
        wb.history_watch(&paths);
        let inline = t.elapsed();
        assert_eq!(wb.history.revisions(&paths[0]).len(), 2);
        // On a worker: the UI thread's part only.
        change(2);
        wb.history_jobs.threaded = true;
        let t = std::time::Instant::now();
        wb.history_watch(&paths);
        let ui = t.elapsed();
        let t = std::time::Instant::now();
        let recording = wb.wait_history_jobs_for_tests();
        let worker = t.elapsed() - recording;
        assert_eq!(wb.history.revisions(&paths[n - 1]).len(), 3);
        eprintln!(
            "history_watch, {n} changed files: all on the UI thread {inline:?}; \
             now the UI thread picks them in {ui:?} and records them on the wake in \
             {recording:?}, the worker reads them in {worker:?}"
        );
        assert!(
            (ui + recording) * 4 < inline,
            "{ui:?} + {recording:?} vs {inline:?}"
        );
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&store);
    }
}
