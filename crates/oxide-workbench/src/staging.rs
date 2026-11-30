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
}
