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

use crate::{Workbench, git, partial};

impl Workbench {
    /// Whether the staging area is on.
    pub(crate) fn staging_on(&self) -> bool {
        self.settings.bool("git.staging_area")
    }

    /// Each frame: the Commit window and the markers follow the setting.
    pub(crate) fn sync_staging(&mut self, tree: &mut WidgetTree) {
        let on = self.staging_on();
        let was = self.staging_shown;
        if was == Some(on) {
            return;
        }
        self.staging_shown = Some(on);
        // Off from the start: nothing to change.
        if was.is_none() && !on {
            return;
        }
        self.git
            .staging
            .store(on, std::sync::atomic::Ordering::Relaxed);
        self.commit.set_staging(tree, on);
        if !on {
            self.stage_entries.clear();
            // The checkboxes' list, from the status as it is.
            let mut files: Vec<oxide_git::FileStatus> = self
                .git
                .status
                .iter()
                .map(|(p, k)| oxide_git::FileStatus {
                    path: p.clone(),
                    kind: *k,
                })
                .collect();
            files.sort_by(|a, b| a.path.cmp(&b.path));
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
        entries: Vec<oxide_git::stage::StageEntry>,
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
        let title = if stage { "Stage" } else { "Unstage" };
        self.git.run(title, move |root| {
            if stage {
                oxide_git::stage::stage(root, &paths)
            } else {
                oxide_git::stage::unstage(root, &paths)
            }
        });
    }

    /// A staged or unstaged file's diff: its texts read off the UI
    /// thread, then the tab.
    pub(crate) fn stage_diff(&mut self, path: PathBuf, staged: bool, refresh: bool) {
        self.git.spawn(move |root| {
            let head = oxide_git::cli::text_at_rev(root, "HEAD", &path);
            let index = oxide_git::stage::index_text(root, &path);
            git::Done::StageTexts {
                path,
                staged,
                head,
                index,
                refresh,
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
        d.set_stage(staged);
    }

    /// A diff's stage or unstage arrows clicked (D-655): the change, by
    /// its lines on the right (the index's for a staged diff, the file's
    /// for an unstaged one).
    pub(crate) fn run_stage_arrows(&mut self, tree: &mut WidgetTree) {
        let mut asks = Vec::new();
        for d in &mut self.diffs {
            if let Some((staged, lines)) = d.take_stage_ask() {
                asks.push((d.container, staged, lines));
            }
        }
        for (container, staged, lines) in asks {
            let Some(path) = self.diff_path(container) else {
                continue;
            };
            if staged {
                self.unstage_change(path, lines);
            } else {
                self.stage_change(tree, path, None, lines);
            }
        }
    }

    /// The file a diff tab shows.
    fn diff_path(&self, container: oxide_ui::kit::WidgetId) -> Option<PathBuf> {
        self.diffs
            .iter()
            .find(|d| d.container == container)
            .and_then(|d| d.file.clone())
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
        self.git.run("Stage Changes", move |root| {
            let (now, format) = match text {
                Some(t) => t,
                None => oxide_text::read_text(&path)
                    .map_err(|e| format!("can't read {}: {e}", path.display()))?,
            };
            let index = oxide_git::stage::index_text(root, &path).unwrap_or_default();
            let only = partial::Selection {
                only: Some(lines),
                ..Default::default()
            };
            let staged = partial::content(&index, &now, &only);
            oxide_git::stage::set_index(root, &path, &oxide_text::encode(&staged, &format))
        });
    }

    /// Unstage the staged change at `index_lines` (its lines in the
    /// index): the index gets `HEAD`'s lines back for it.
    pub(crate) fn unstage_change(&mut self, path: PathBuf, index_lines: std::ops::Range<usize>) {
        self.git.run("Unstage Changes", move |root| {
            let head = oxide_git::cli::text_at_rev(root, "HEAD", &path).unwrap_or_default();
            let index = oxide_git::stage::index_text(root, &path).unwrap_or_default();
            let keyed = partial::keyed(&head, &index);
            let mut sel = partial::Selection::default();
            for (k, c) in &keyed {
                let same = if index_lines.is_empty() || c.new.is_empty() {
                    c.new.start == index_lines.start
                } else {
                    c.new.start < index_lines.end && index_lines.start < c.new.end
                };
                if same {
                    sel.excluded.insert(*k);
                }
            }
            let text = partial::content(&head, &index, &sel);
            let format = oxide_text::read_text(&path)
                .map(|(_, f)| f)
                .unwrap_or_default();
            oxide_git::stage::set_index(root, &path, &oxide_text::encode(&text, &format))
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
        self.git.run("Stage Lines", move |root| {
            let (now, format) = match text {
                Some(t) => t,
                None => oxide_text::read_text(&path)
                    .map_err(|e| format!("can't read {}: {e}", path.display()))?,
            };
            let index = oxide_git::stage::index_text(root, &path).unwrap_or_default();
            let sel = partial::lines_only(&index, &now, rows);
            let staged = partial::content(&index, &now, &sel);
            oxide_git::stage::set_index(root, &path, &oxide_text::encode(&staged, &format))
        });
    }

    /// Unstage Lines (D-656): what's staged on lines `rows` of the index
    /// put back as `HEAD` has it.
    pub(crate) fn unstage_lines(&mut self, path: PathBuf, rows: std::ops::Range<usize>) {
        self.git.run("Unstage Lines", move |root| {
            let head = oxide_git::cli::text_at_rev(root, "HEAD", &path).unwrap_or_default();
            let index = oxide_git::stage::index_text(root, &path).unwrap_or_default();
            let sel = partial::lines_except(&head, &index, rows);
            let text = partial::content(&head, &index, &sel);
            let format = oxide_text::read_text(&path)
                .map(|(_, f)| f)
                .unwrap_or_default();
            oxide_git::stage::set_index(root, &path, &oxide_text::encode(&text, &format))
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
        self.git.spawn(move |root| {
            let head = oxide_git::cli::text_at_rev(root, "HEAD", &path);
            let index = oxide_git::stage::index_text(root, &path);
            git::Done::ThreeWayTexts {
                path,
                head,
                index,
                refresh,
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
    ) {
        let (head, index) = (head.unwrap_or_default(), index.unwrap_or_default());
        if let Some(t) = self.threeways.iter_mut().find(|t| t.path == path) {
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
        self.threeways.retain(|t| open.contains(&t.container));
        let mut effects = Vec::new();
        for t in &mut self.threeways {
            for e in t.sync(tree) {
                effects.push((t.path.clone(), e));
            }
        }
        for (path, e) in effects {
            match e {
                crate::stage3::Effect::Stage(lines) => self.stage_change(tree, path, None, lines),
                crate::stage3::Effect::Unstage(lines) => self.unstage_change(path, lines),
            }
        }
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
        if let Some((path, pane)) = self
            .threeways
            .iter()
            .find_map(|t| Some((t.path.clone(), t.pane_of(focus)?)))
        {
            match (pane, action) {
                (2, a) if *a == STAGE_LINES => self.stage_lines(tree, path, None, rows),
                (1, a) if *a == UNSTAGE_LINES => self.unstage_lines(path, rows),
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
        if let Some((path, staged)) = self
            .diffs
            .iter()
            .find_map(|d| (d.panes()[1] == focus).then(|| Some((d.file.clone()?, d.stage())))?)
        {
            match (staged, action) {
                (Some(false), a) if *a == STAGE_LINES => self.stage_lines(tree, path, None, rows),
                (Some(true), a) if *a == UNSTAGE_LINES => self.unstage_lines(path, rows),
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
