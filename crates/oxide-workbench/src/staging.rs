//! The staging area (D-655), IntelliJ's (Settings ▸ Version Control ▸
//! Git ▸ Enable staging area, off to start): the Commit window shows what's
//! staged and what isn't (Staged, Unstaged, Untracked, Unmerged) with
//! Stage and Unstage on each file and group; Commit commits what's staged
//! (or, with nothing staged and **Commit All when Nothing Is Staged**,
//! every tracked change: "Commit All"); the gutter marks staged lines
//! hollow, and a marker stages or unstages its change; a staged file's
//! diff is HEAD against the index, an unstaged one's the index against
//! the file, each change with an arrow to unstage or stage it.

use std::path::{Path, PathBuf};

use oxide_editor::EditorView;
use oxide_ui::kit::WidgetTree;

use crate::commit::Layout;
use crate::{Workbench, git, partial};

/// The index with the change at `lines` (the file's lines) of `now`
/// staged.
pub(crate) fn staged_with(index: &str, now: &str, lines: std::ops::Range<usize>) -> String {
    let only = partial::Selection {
        only: Some(lines),
        ..Default::default()
    };
    partial::content(index, now, &only)
}

/// The index with the staged change at `index_lines` (its lines in the
/// index) put back as `HEAD` has it.
pub(crate) fn unstaged_without(
    head: &str,
    index: &str,
    index_lines: std::ops::Range<usize>,
) -> String {
    let mut sel = partial::Selection::default();
    for (k, c) in partial::keyed(head, index) {
        let same = if index_lines.is_empty() || c.new.is_empty() {
            c.new.start == index_lines.start
        } else {
            c.new.start < index_lines.end && index_lines.start < c.new.end
        };
        if same {
            sel.excluded.insert(k);
        }
    }
    partial::content(head, index, &sel)
}

/// Index writes from the views that edit it (D-656, D-657), each file's last: held
/// while one writes, and while a view's refresh reads the index, so the
/// read knows which writes it follows.
pub(crate) fn index_writes()
-> std::sync::MutexGuard<'static, std::collections::HashMap<PathBuf, u64>> {
    use std::sync::{Mutex, OnceLock};
    static DONE: OnceLock<Mutex<std::collections::HashMap<PathBuf, u64>>> = OnceLock::new();
    DONE.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

impl Workbench {
    /// What the Commit window shows: the current change of a repository
    /// that has one, the staging area where it's turned on and the system
    /// has one, else the changelists.
    pub(crate) fn commit_layout(&self) -> Layout {
        if self.change_root().is_some() {
            return Layout::Change;
        }
        let staging = self.settings.bool("git.staging_area");
        match staging && self.vcs_offers(&crate::STAGE_ALL) {
            true => Layout::StagingArea,
            false => Layout::Changelists,
        }
    }

    /// Whether the staging area is on, and the system has one.
    pub(crate) fn staging_on(&self) -> bool {
        self.commit_layout() == Layout::StagingArea
    }

    /// Each frame: the Commit window and the markers follow the setting.
    pub(crate) fn sync_commit_layout(&mut self, tree: &mut WidgetTree) {
        let (layout, root) = (self.commit_layout(), self.change_root());
        // The list starts as the changelists: nothing to change then.
        if self.layout_shown == (layout, root.clone()) {
            return;
        }
        let (was, _) = std::mem::replace(&mut self.layout_shown, (layout, root));
        // Another repository's change.
        if was == layout {
            let files = self.listed_files();
            self.commit.set_status(tree, &files);
            return;
        }
        let on = layout == Layout::StagingArea;
        self.git
            .staging
            .store(on, std::sync::atomic::Ordering::Relaxed);
        self.commit.set_layout(tree, layout);
        if !on {
            self.stage_entries.clear();
            // The checkboxes' list, from the status as it is.
            let files = self.listed_files();
            self.commit.set_status(tree, &files);
        }
        self.commit.set_commit_label(tree, "Commit");
        self.git.forget_markers();
        self.git.refresh();
    }

    /// The staged and unstaged state, read.
    pub(crate) fn stage_status_loaded(
        &mut self,
        tree: &mut WidgetTree,
        entries: Vec<oxide_vcs::StageEntry>,
    ) {
        if !self.staging_on() {
            return;
        }
        self.commit.set_stage(tree, &entries);
        self.stage_entries = entries;
        // What's staged may have changed: the markers again.
        self.git.forget_markers();
        let label = if self.commit_all() {
            "Commit All"
        } else {
            "Commit"
        };
        self.commit.set_commit_label(tree, label);
    }

    /// Nothing is staged and Commit All when Nothing Is Staged is on.
    pub(crate) fn commit_all(&self) -> bool {
        self.settings.bool("git.commit_all_when_nothing_staged")
            && !self.stage_entries.iter().any(|e| e.staged.is_some())
    }

    /// The files a staging-area commit takes (what's staged, or every
    /// tracked change with Commit All), for the commit checks.
    pub(crate) fn staged_files(&self) -> Vec<PathBuf> {
        let all = self.commit_all();
        self.stage_entries
            .iter()
            .filter(|e| {
                if all {
                    !e.untracked && !e.unmerged
                } else {
                    e.staged.is_some()
                }
            })
            .map(|e| e.path.clone())
            .collect()
    }

    /// Stage or unstage files (the rows' + and −).
    pub(crate) fn stage_files(&mut self, paths: Vec<PathBuf>, stage: bool) {
        // What's staged is what's on disk.
        // Each repository's files in it (S16).
        let title = if stage { "Stage" } else { "Unstage" };
        let mut by_root: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
        for p in paths {
            let Some(root) = self.git.root_of(&p) else {
                continue;
            };
            match by_root.iter_mut().find(|(r, _)| *r == root) {
                Some((_, v)) => v.push(p),
                None => by_root.push((root, vec![p])),
            }
        }
        for (root, paths) in by_root {
            self.git.run_index(&root, title, move |_, index| {
                if stage {
                    index.stage(&paths)
                } else {
                    index.unstage(&paths)
                }
            });
        }
    }

    /// A staged or unstaged file's diff: its texts read off the UI
    /// thread, then the tab.
    pub(crate) fn stage_diff(&mut self, path: PathBuf, staged: bool, refresh: bool) {
        let at = path.clone();
        self.git.spawn_repo(&at, move |repo| {
            let head = git::current_text(repo, &path);
            let writes = index_writes();
            let seq = writes.get(&path).copied().unwrap_or(0);
            let index = repo.index().and_then(|i| i.text(&path));
            drop(writes);
            git::Done::StageTexts {
                path,
                staged,
                head,
                index,
                refresh,
                seq,
            }
        });
    }

    /// A staged change's diff (HEAD against the index, each change with «
    /// to unstage it), or an unstaged one's (the index against the file,
    /// each with » to stage it).
    pub(crate) fn open_stage_diff(
        &mut self,
        tree: &mut WidgetTree,
        path: &Path,
        staged: bool,
        head: Option<String>,
        index: Option<String>,
    ) {
        let index = index.unwrap_or_default();
        if staged {
            self.open_diff_texts(
                tree,
                path,
                head.unwrap_or_default(),
                index,
                "HEAD",
                "Staged",
            );
        } else {
            self.open_diff(tree, path, index, "Staged");
        }
        let Some(d) = self.diffs.last_mut() else {
            return;
        };
        d.set_stage(tree, staged);
    }

    /// A diff's stage or unstage arrows clicked (D-655): the change, by
    /// its lines on the right (the index's for a staged diff, the file's
    /// for an unstaged one).
    pub(crate) fn run_stage_arrows(&mut self, tree: &mut WidgetTree) {
        let mut asks = Vec::new();
        // On the texts shown, what's typed in the index's pane with them
        // (D-657).
        for d in &mut self.diffs {
            let Some((staged, lines)) = d.take_stage_ask() else {
                continue;
            };
            let (Some(path), Some(index), Some(other)) =
                (d.file.clone(), d.index_text(tree), d.other_text(tree))
            else {
                continue;
            };
            let text = if staged {
                unstaged_without(&other, &index, lines)
            } else {
                staged_with(&index, &other, lines)
            };
            d.set_index_text(tree, &text);
            asks.push((path, text));
        }
        for (path, text) in asks {
            self.write_index(path, text);
        }
    }

    /// Stage the change at `lines` (the file's lines now): the index gets
    /// it, from the editor's text if it's open (`editor`), else the disk's.
    pub(crate) fn stage_change(
        &mut self,
        tree: &mut WidgetTree,
        path: PathBuf,
        editor: Option<oxide_ui::kit::WidgetId>,
        lines: std::ops::Range<usize>,
    ) {
        let editor = editor.or_else(|| {
            self.all_docs()
                .into_iter()
                .find(|(_, p)| *p == path)
                .map(|(e, _)| e)
        });
        let text = editor.and_then(|e| {
            tree.get_mut_quiet::<EditorView>(e)
                .map(|v| (v.buffer.text(), v.buffer.format()))
        });
        let at = path.clone();
        self.git.run_index(&at, "Stage Changes", move |_, area| {
            let (now, format) = match text {
                Some(t) => t,
                None => oxide_text::read_text(&path)
                    .map_err(|e| format!("can't read {}: {e}", path.display()))?,
            };
            let index = area.text(&path).unwrap_or_default();
            let staged = staged_with(&index, &now, lines);
            area.set(&path, &oxide_text::encode(&staged, &format))
        });
    }

    /// Unstage the staged change at `index_lines` (its lines in the
    /// index): the index gets `HEAD`'s lines back for it.
    pub(crate) fn unstage_change(&mut self, path: PathBuf, index_lines: std::ops::Range<usize>) {
        let at = path.clone();
        self.git
            .run_index(&at, "Unstage Changes", move |repo, area| {
                let head = git::current_text(repo, &path).unwrap_or_default();
                let index = area.text(&path).unwrap_or_default();
                let text = unstaged_without(&head, &index, index_lines);
                let format = oxide_text::read_text(&path)
                    .map(|(_, f)| f)
                    .unwrap_or_default();
                area.set(&path, &oxide_text::encode(&text, &format))
            });
    }

    /// A marker's Stage or Unstage (D-655).
    pub(crate) fn hunk_stage(
        &mut self,
        tree: &mut WidgetTree,
        editor: oxide_ui::kit::WidgetId,
        hunk: git::Hunk,
        stage: bool,
    ) {
        let Some(path) = self.path_of(editor) else {
            return;
        };
        if stage {
            self.stage_change(tree, path, Some(editor), hunk.marker.lines);
        } else if let Some(lines) = hunk.index_lines {
            self.unstage_change(path, lines);
        }
    }

    /// Stage Lines (D-656): what's changed on lines `rows` of the file
    /// (its text now: the open editor's, else the disk's) into the index.
    pub(crate) fn stage_lines(
        &mut self,
        tree: &mut WidgetTree,
        path: PathBuf,
        editor: Option<oxide_ui::kit::WidgetId>,
        rows: std::ops::Range<usize>,
    ) {
        let editor = editor.or_else(|| {
            self.all_docs()
                .into_iter()
                .find(|(_, p)| *p == path)
                .map(|(e, _)| e)
        });
        let text = editor.and_then(|e| {
            tree.get_mut_quiet::<EditorView>(e)
                .map(|v| (v.buffer.text(), v.buffer.format()))
        });
        let at = path.clone();
        self.git.run_index(&at, "Stage Lines", move |_, area| {
            let (now, format) = match text {
                Some(t) => t,
                None => oxide_text::read_text(&path)
                    .map_err(|e| format!("can't read {}: {e}", path.display()))?,
            };
            let index = area.text(&path).unwrap_or_default();
            let sel = partial::lines_only(&index, &now, rows);
            let staged = partial::content(&index, &now, &sel);
            area.set(&path, &oxide_text::encode(&staged, &format))
        });
    }

    /// Unstage Lines (D-656): what's staged on lines `rows` of the index
    /// put back as `HEAD` has it.
    pub(crate) fn unstage_lines(&mut self, path: PathBuf, rows: std::ops::Range<usize>) {
        let at = path.clone();
        self.git.run_index(&at, "Unstage Lines", move |repo, area| {
            let head = git::current_text(repo, &path).unwrap_or_default();
            let index = area.text(&path).unwrap_or_default();
            let sel = partial::lines_except(&head, &index, rows);
            let text = partial::content(&head, &index, &sel);
            let format = oxide_text::read_text(&path)
                .map(|(_, f)| f)
                .unwrap_or_default();
            area.set(&path, &oxide_text::encode(&text, &format))
        });
    }

    /// Rollback Lines (⌥⌘Z, D-656): the changed lines `rows` (the caret's
    /// change, with no selection) put back as they were (in the index,
    /// with the staging area; else at `HEAD`), as one undo step. Whether
    /// any were.
    pub(crate) fn rollback_lines(
        &mut self,
        tree: &mut WidgetTree,
        editor: oxide_ui::kit::WidgetId,
        rows: std::ops::Range<usize>,
    ) -> bool {
        let Some(hunks) = self.git.hunks.get(&editor).cloned() else {
            return false;
        };
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return false;
        };
        let rope = e.buffer.rope().clone();
        let at = |l: usize| rope.line_to_char(l.min(rope.len_lines()));
        let mut edits = Vec::new();
        for h in hunks.iter().filter(|h| !h.marker.staged) {
            let lines = h.marker.lines.clone();
            let meets = if lines.is_empty() {
                rows.start <= lines.start && lines.start <= rows.end.max(rows.start)
            } else {
                lines.start < rows.end.max(rows.start + 1) && rows.start < lines.end
            };
            if !meets {
                continue;
            }
            let range = at(lines.start)..at(lines.end);
            let now: String = rope.slice(range.clone()).to_string();
            // `rows` within the change (none: all of it).
            let rel = if rows.is_empty() || lines.is_empty() {
                0..0
            } else {
                rows.start.max(lines.start) - lines.start..rows.end.min(lines.end) - lines.start
            };
            let sel = partial::lines_except(&h.old_text, &now, rel);
            let back = partial::content(&h.old_text, &now, &sel);
            edits.push((range, back));
        }
        if edits.is_empty() {
            return false;
        }
        let rects = e.apply_edits_keeping_caret(edits);
        for r in rects {
            tree.invalidate(r);
        }
        true
    }

    /// The lines an editor's selection covers (empty at the caret's line
    /// with no selection), as rows.
    pub(crate) fn selected_rows(
        tree: &mut WidgetTree,
        editor: oxide_ui::kit::WidgetId,
    ) -> Option<std::ops::Range<usize>> {
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let sel = e.buffer.sel.range();
        let (first, _) = e.buffer.char_to_line_col(sel.start);
        if sel.is_empty() {
            return Some(first..first);
        }
        let (last, col) = e.buffer.char_to_line_col(sel.end);
        // A selection ending at a line's start doesn't take that line.
        let end = if col == 0 && last > first {
            last
        } else {
            last + 1
        };
        Some(first..end)
    }

    /// Compare HEAD, Staged and Local Versions (D-656): the file's texts
    /// read off the UI thread, then the tab (or the open one, forward).
    pub(crate) fn show_three_way(&mut self, tree: &mut WidgetTree, path: PathBuf, refresh: bool) {
        if !refresh && let Some(t) = self.threeways.iter().find(|t| t.path == path) {
            let c = t.container;
            self.select_tab(tree, c);
            return;
        }
        let at = path.clone();
        self.git.spawn_repo(&at, move |repo| {
            let head = git::current_text(repo, &path);
            // Read between writes, knowing which it follows.
            let writes = index_writes();
            let seq = writes.get(&path).copied().unwrap_or(0);
            let index = repo.index().and_then(|i| i.text(&path));
            drop(writes);
            git::Done::ThreeWayTexts {
                path,
                head,
                index,
                refresh,
                seq,
            }
        });
    }

    /// The texts read: the tab opened, or an open one's texts replaced.
    pub(crate) fn three_way_texts(
        &mut self,
        tree: &mut WidgetTree,
        path: PathBuf,
        head: Option<String>,
        index: Option<String>,
        refresh: bool,
        seq: u64,
    ) {
        let (head, index) = (head.unwrap_or_default(), index.unwrap_or_default());
        if let Some(t) = self.threeways.iter_mut().find(|t| t.path == path) {
            // An index read before the last write is stale.
            let written = self.index_written.get(&path).copied().unwrap_or(0);
            let index = (seq >= written).then_some(index);
            t.set_texts(tree, head, index);
            return;
        }
        if refresh {
            return;
        }
        // The file's document, opened if it isn't.
        let primary = match self.primaries.get(&path).copied() {
            Some(e) => e,
            None => {
                if let Err(e) = self.open(tree, &path) {
                    self.notice = Some(format!("Can't open {}: {e}", path.display()));
                    return;
                }
                match self.all_docs().into_iter().find(|(_, p)| *p == path) {
                    Some((e, _)) => e,
                    None => return,
                }
            }
        };
        let Some(view) = tree
            .get_mut_quiet::<EditorView>(primary)
            .map(|e| e.share((self.highlighter_for)(&path)))
        else {
            return;
        };
        let rel = path
            .strip_prefix(&self.root_dir)
            .unwrap_or(&path)
            .display()
            .to_string();
        let hl = &self.highlighter_for;
        let p = path.clone();
        let tab =
            crate::stage3::ThreeWayTab::new(tree, path.clone(), &rel, head, index, view, &|| {
                hl(&p)
            });
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let title = path.with_file_name(format!("Staged: {name}"));
        let container = tab.container;
        self.editors.add_widget(tree, &title, container);
        self.threeways.push(tab);
    }

    /// Each frame: the three-way tabs synced, their arrows' changes made.
    pub(crate) fn run_three_ways(
        &mut self,
        tree: &mut WidgetTree,
        open: &[oxide_ui::kit::WidgetId],
    ) {
        let mut effects = Vec::new();
        // A tab closed: what was typed in its staged pane, saved.
        for t in &mut self.threeways {
            if !open.contains(&t.container)
                && let Some(text) = t.take_unsaved()
            {
                effects.push((t.path.clone(), crate::stage3::Effect::SetIndex(text)));
            }
        }
        self.threeways.retain(|t| open.contains(&t.container));
        for t in &mut self.threeways {
            for e in t.sync(tree) {
                effects.push((t.path.clone(), e));
            }
        }
        for (path, e) in effects {
            match e {
                crate::stage3::Effect::SetIndex(text) => self.write_index(path, text),
            }
        }
    }

    /// What's typed in the index's panes (three-way views, staging diffs)
    /// saved into the index (Save All).
    pub(crate) fn save_index_edits(&mut self) {
        for (path, text) in self.unsaved_index_edits() {
            self.write_index(path, text);
        }
    }

    fn unsaved_index_edits(&mut self) -> Vec<(PathBuf, String)> {
        let mut out: Vec<_> = self
            .threeways
            .iter_mut()
            .filter_map(|t| Some((t.path.clone(), t.take_unsaved()?)))
            .collect();
        for d in &mut self.diffs {
            if let (Some(path), Some(text)) = (d.file.clone(), d.take_unsaved()) {
                out.push((path, text));
            }
        }
        out
    }

    /// Staging diffs closing: what was typed in their index panes saved.
    pub(crate) fn save_closed_diffs(&mut self, open: &[oxide_ui::kit::WidgetId]) {
        let mut out = Vec::new();
        for d in &mut self.diffs {
            if !open.contains(&d.container)
                && let (Some(path), Some(text)) = (d.file.clone(), d.take_unsaved())
            {
                out.push((path, text));
            }
        }
        for (path, text) in out {
            self.write_index(path, text);
        }
    }

    /// The three-way tabs' staged panes saved into the index now, on this
    /// thread (quitting).
    pub(crate) fn save_index_edits_now(&mut self) {
        for (path, text) in self.unsaved_index_edits() {
            let Some(repo) = self.git.repository(&path) else {
                continue;
            };
            let format = oxide_text::read_text(&path)
                .map(|(_, f)| f)
                .unwrap_or_default();
            let bytes = oxide_text::encode(&text, &format);
            let _writing = index_writes();
            let area = repo.index().ok_or_else(|| git::NO_INDEX.to_string());
            if let Err(e) = area.and_then(|i| i.set(&path, &bytes)) {
                eprintln!("can't save the staged {}: {e}", path.display());
            }
        }
    }

    /// Put `text` in the index as `path`'s, off the UI thread, in the file's
    /// line ends. Writes run on threads of their own: a later one for the
    /// same file always wins.
    pub(crate) fn write_index(&mut self, path: PathBuf, text: String) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed) + 1;
        self.index_written.insert(path.clone(), seq);
        let at = path.clone();
        self.git.run_index(&at, "Save Staged", move |_, area| {
            let mut done = index_writes();
            if done.get(&path).is_some_and(|d| *d > seq) {
                return Ok(());
            }
            done.insert(path.clone(), seq);
            let format = oxide_text::read_text(&path)
                .map(|(_, f)| f)
                .unwrap_or_default();
            area.set(&path, &oxide_text::encode(&text, &format))
        });
    }

    /// Stage Lines, Unstage Lines and Rollback Lines (D-656), where the
    /// focus is: a three-way view's middle (the index) or right pane, a
    /// staging diff's right pane, or an editor.
    pub(crate) fn lines_action(
        &mut self,
        tree: &mut WidgetTree,
        action: &oxide_ui::kit::Action,
    ) -> bool {
        use crate::workbench_actions::{ROLLBACK_LINES, STAGE_LINES, UNSTAGE_LINES};
        let Some(focus) = tree.focused() else {
            return false;
        };
        let Some(rows) = Self::selected_rows(tree, focus) else {
            return false;
        };
        let staging = self.staging_on();
        // The three-way view.
        if let Some((t, pane)) = self
            .threeways
            .iter()
            .enumerate()
            .find_map(|(i, t)| Some((i, t.pane_of(focus)?)))
        {
            let path = self.threeways[t].path.clone();
            match (pane, action) {
                (2, a) if *a == STAGE_LINES => {
                    let crate::stage3::Effect::SetIndex(text) =
                        self.threeways[t].stage_lines(tree, rows);
                    self.write_index(path, text);
                }
                (1, a) if *a == UNSTAGE_LINES => {
                    let crate::stage3::Effect::SetIndex(text) =
                        self.threeways[t].unstage_lines(tree, rows);
                    self.write_index(path, text);
                }
                (2, a) if *a == ROLLBACK_LINES => {
                    let editor = self.primaries.get(&path).copied();
                    if let Some(e) = editor {
                        self.rollback_lines(tree, e, rows);
                    }
                }
                _ => self.notice = Some("Not in this pane".into()),
            }
            return true;
        }
        // A staging diff's right side: the file (unstaged), or the index.
        if let Some((d, path, staged)) = self.diffs.iter().enumerate().find_map(|(i, d)| {
            (d.panes()[1] == focus).then(|| Some((i, d.file.clone()?, d.stage())))?
        }) {
            // On the texts shown (D-657).
            let texts = |wb: &mut Self, tree: &mut WidgetTree| {
                let d = &wb.diffs[d];
                Some((d.index_text(tree)?, d.other_text(tree)?))
            };
            match (staged, action) {
                (Some(false), a) if *a == STAGE_LINES => {
                    if let Some((index, now)) = texts(self, tree) {
                        let sel = partial::lines_only(&index, &now, rows);
                        let text = partial::content(&index, &now, &sel);
                        self.diffs[d].set_index_text(tree, &text);
                        self.write_index(path, text);
                    }
                }
                (Some(true), a) if *a == UNSTAGE_LINES => {
                    if let Some((index, head)) = texts(self, tree) {
                        let sel = partial::lines_except(&head, &index, rows);
                        let text = partial::content(&head, &index, &sel);
                        self.diffs[d].set_index_text(tree, &text);
                        self.write_index(path, text);
                    }
                }
                (_, a) if *a == ROLLBACK_LINES && staged != Some(true) => {
                    if let Some(e) = self.primaries.get(&path).copied() {
                        self.rollback_lines(tree, e, rows);
                    }
                }
                _ => self.notice = Some("Not in this diff".into()),
            }
            return true;
        }
        // An editor.
        let Some(path) = self.path_of(focus) else {
            return false;
        };
        if *action == ROLLBACK_LINES {
            if !self.rollback_lines(tree, focus, rows) {
                self.notice = Some("No changes here".into());
            }
        } else if !staging {
            self.notice = Some("Turn on the staging area to stage lines".into());
        } else if *action == STAGE_LINES {
            self.stage_lines(tree, path, Some(focus), rows);
        } else {
            // The file's lines to the index's: through the staged changes
            // there (their lines are the same in both).
            let hunks = self.git.hunks.get(&focus).cloned().unwrap_or_default();
            let mut any = false;
            for h in hunks.iter().filter(|h| h.marker.staged) {
                let Some(il) = h.index_lines.clone() else {
                    continue;
                };
                let lines = h.marker.lines.clone();
                let meets = if lines.is_empty() {
                    rows.start <= lines.start && lines.start <= rows.end.max(rows.start)
                } else {
                    lines.start < rows.end.max(rows.start + 1) && rows.start < lines.end
                };
                if !meets {
                    continue;
                }
                let shift = |l: usize| l + il.start - lines.start;
                let index_rows = if rows.is_empty() || lines.is_empty() {
                    il.start..il.start
                } else {
                    shift(rows.start.max(lines.start))..shift(rows.end.min(lines.end))
                };
                self.unstage_lines(path.clone(), index_rows);
                any = true;
            }
            if !any {
                self.notice = Some("No staged changes here".into());
            }
        }
        true
    }
}
