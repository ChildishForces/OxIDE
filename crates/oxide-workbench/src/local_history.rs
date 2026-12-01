//! Local History beyond one file (D-815 to D-817): a folder's, the
//! project's or several files' history (`history_window`), what a
//! deletion and changes on disk keep, labels, and reverting a change.

use std::path::{Path, PathBuf};

use oxide_editor::EditorView;
use oxide_ui::kit::WidgetTree;

use crate::Workbench;
use crate::history::{self, Restore};
use crate::history_window::{FolderHistory, Outcome};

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
            Outcome::Revert(plan, what) => self.apply_restore(tree, plan, &what),
        }
    }

    /// Put files back as `plan` says (D-815): an open file's editor takes
    /// the text (one undo step) and is saved; others are written (their
    /// folders made); files that didn't exist go to the Trash. Local
    /// History keeps the result as one change, "Revert to …".
    pub(crate) fn apply_restore(&mut self, tree: &mut WidgetTree, plan: Vec<Restore>, what: &str) {
        if plan.is_empty() {
            self.notice = Some("Nothing to revert".into());
            return;
        }
        // What's open is kept as it is now first.
        self.save_all(tree);
        self.run_history(tree);
        let label = format!("Revert to {what}");
        let docs = self.all_docs();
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
                    if cfg!(test) {
                        // Tests never touch the Trash (their files are in a
                        // temporary folder).
                        self.close_docs_under_for_history(tree, &path);
                        let _ = std::fs::remove_file(&path);
                    } else {
                        self.delete_path(tree, &path);
                    }
                    if !path.exists() {
                        self.history.deleted(&path, &label);
                        done += 1;
                    }
                }
            }
        }
        self.history.unpin();
        // The project view and the index see the new files (as Reload
        // from Disk does).
        self.notice = Some(if failed.is_empty() {
            format!(
                "Reverted {done} file{} to {what}",
                if done == 1 { "" } else { "s" }
            )
        } else {
            format!("Couldn't revert {}", failed.join("; "))
        });
    }

    /// Before files at or under `path` are deleted from OxIDE (D-815):
    /// their texts (open ones' saved text) kept, then their deletion, as
    /// one change. At most [`history::MAX_DELETED_FILES`] files and
    /// [`history::MAX_DELETED_BYTES`] are read; others are only marked.
    pub(crate) fn history_before_delete(&mut self, path: &Path) {
        if !self.history_on() {
            return;
        }
        let mut files = Vec::new();
        collect_files(path, &mut files, history::MAX_DELETED_FILES);
        self.history.pin();
        let mut bytes = 0usize;
        for f in &files {
            if bytes > history::MAX_DELETED_BYTES {
                break;
            }
            let Ok(meta) = std::fs::metadata(f) else {
                continue;
            };
            if meta.len() as usize > history::MAX_TEXT {
                continue;
            }
            if let Ok((text, _)) = oxide_text::read_text(f) {
                bytes += text.len();
                self.history.record(f, &text, "Deleting");
            }
        }
        let mut gone = files;
        for p in self.history.live_under(path) {
            if !gone.contains(&p) {
                gone.push(p);
            }
        }
        for f in &gone {
            self.history.deleted(f, "Deleting");
        }
        self.history.unpin();
    }

    /// Changes on disk Local History knows of (D-815): a file it has kept
    /// that's gone is marked deleted ("External deletion"); one that
    /// changed while not open has its new text kept ("External change").
    pub(crate) fn history_watch(&mut self, paths: &[PathBuf]) {
        if !self.history_on() {
            return;
        }
        let open: Vec<PathBuf> = self.all_docs().into_iter().map(|(_, p)| p).collect();
        let mut known: Vec<PathBuf> = Vec::new();
        for p in paths {
            if p.exists() {
                if p.is_file() && self.history.latest(p).is_some() {
                    known.push(p.clone());
                }
            } else {
                // A file, or a folder whose files went with it.
                for f in self.history.live_under(p) {
                    if !f.exists() && !known.contains(&f) {
                        known.push(f);
                    }
                }
            }
        }
        if known.is_empty() {
            return;
        }
        self.history.pin();
        for p in known {
            if !p.exists() {
                self.history.deleted(&p, "External deletion");
            } else if !open.contains(&p)
                && std::fs::metadata(&p).is_ok_and(|m| m.len() as usize <= history::MAX_TEXT)
                && let Ok((text, _)) = oxide_text::read_text(&p)
            {
                self.history.record(&p, &text, "External change");
            }
        }
        self.history.unpin();
    }

    /// Close (saving) the tabs of files at or under `path`.
    fn close_docs_under_for_history(&mut self, tree: &mut WidgetTree, path: &Path) {
        self.close_docs_under(tree, path);
    }
}

/// The files at or under `path`, at most `max`, not following links.
fn collect_files(path: &Path, out: &mut Vec<PathBuf>, max: usize) {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_file() {
        if out.len() < max {
            out.push(path.to_path_buf());
        }
        return;
    }
    if !meta.is_dir() {
        return;
    }
    let Ok(rd) = std::fs::read_dir(path) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for e in entries {
        if out.len() >= max {
            return;
        }
        collect_files(&e, out, max);
    }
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
