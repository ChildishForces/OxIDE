//! Checks of pasted code (S23): a profile's `PasteCheck` looks at what was
//! pasted, on a worker, and what it offers (a dependency to add) is listed
//! in a dialog, each ticked; OK puts each ticked offer's text into its
//! files. Also where completion items' inserts into other files land
//! (`FileInsert`, both): into the file's editor when it's open, as one
//! undo step, else on disk.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};

use oxide_editor::EditorView;
use oxide_ui::kit::WidgetTree;

use crate::Workbench;
use crate::import_dialog::ImportDialog;
use crate::profile::{FileInsert, PasteCheck, PasteOffer};

/// A check's answer: its dialog's title and prompt, and its offers.
type Done = (&'static str, &'static str, Vec<PasteOffer>);

pub struct PasteChecks {
    pub checks: Vec<PasteCheck>,
    done: (Sender<Done>, Receiver<Done>),
    /// Answers waiting for the dialog.
    queued: Vec<Done>,
    dialog: Option<(ImportDialog, Vec<PasteOffer>)>,
}

impl Default for PasteChecks {
    fn default() -> Self {
        Self {
            checks: Vec::new(),
            done: channel(),
            queued: Vec::new(),
            dialog: None,
        }
    }
}

/// `text` with `insert` made: at the start of its line, or appended on a
/// line of its own past the end. Returns the byte where it went.
pub fn insert_at(text: &str, insert: &FileInsert) -> (usize, String) {
    let mut at = 0;
    for _ in 0..insert.line {
        match text[at..].find('\n') {
            Some(i) => at += i + 1,
            None => {
                at = text.len();
                break;
            }
        }
    }
    let past_end = at == text.len();
    let lead = if past_end && !text.is_empty() && !text.ends_with('\n') {
        "\n"
    } else {
        ""
    };
    (at, format!("{lead}{}", insert.text))
}

impl Workbench {
    /// Each frame: start the checks for code just pasted into the active
    /// editor, show their offers, and make the inserts accepted.
    pub(crate) fn run_paste_checks(&mut self, tree: &mut WidgetTree) {
        let inserts: Vec<FileInsert> = self
            .analysis
            .completion
            .file_inserts
            .borrow_mut()
            .drain(..)
            .collect();
        for i in &inserts {
            self.insert_into_file(tree, i);
        }
        if let Some(editor) = self.editors.active().map(|d| d.editor)
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
            && let Some(path) = e.path.clone()
        {
            let pasted = e.take_pasted_text();
            if !pasted.is_empty() {
                self.start_paste_checks(&path, pasted);
            }
        }
        while let Ok(d) = self.paste_checks.done.1.try_recv() {
            if !d.2.is_empty() {
                self.paste_checks.queued.push(d);
            }
        }
        if self.paste_checks.dialog.is_none() && !self.paste_checks.queued.is_empty() {
            let (title, prompt, offers) = self.paste_checks.queued.remove(0);
            let titles = offers.iter().map(|o| o.title.clone()).collect();
            let d = ImportDialog::show_titled(tree, title, prompt, titles);
            self.paste_checks.dialog = Some((d, offers));
        }
        let Some((d, _)) = &mut self.paste_checks.dialog else {
            return;
        };
        let Some(ticked) = d.sync(tree) else {
            return;
        };
        let (_, offers) = self.paste_checks.dialog.take().unwrap();
        for i in ticked {
            for insert in offers.get(i).map(|o| o.inserts.clone()).unwrap_or_default() {
                self.insert_into_file(tree, &insert);
            }
        }
    }

    fn start_paste_checks(&mut self, path: &std::path::Path, pasted: Vec<String>) {
        let checks: Vec<PasteCheck> = self
            .paste_checks
            .checks
            .iter()
            .filter(|c| crate::profile::file_is(&c.names, &c.extensions, path))
            .filter(|c| c.setting.is_none_or(|s| self.settings.bool(s)))
            .cloned()
            .collect();
        for c in checks {
            let (tx, path, text) = (
                self.paste_checks.done.0.clone(),
                path.to_path_buf(),
                pasted.join("\n"),
            );
            let wake = self.waker.clone();
            let work = move || {
                let offers = (c.check)(&path, &text);
                let _ = tx.send((c.title, c.prompt, offers));
                if let Some(w) = wake {
                    w.wake();
                }
            };
            if self.waker.is_some() {
                std::thread::spawn(work);
            } else {
                work();
            }
        }
    }

    /// Put `insert` into its file: its editor's text if it's open (one
    /// undo step), else the disk's.
    pub(crate) fn insert_into_file(&mut self, tree: &mut WidgetTree, insert: &FileInsert) {
        let open = self
            .all_docs()
            .into_iter()
            .find(|(_, p)| *p == insert.path)
            .map(|(e, _)| e);
        if let Some(editor) = open
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
        {
            let text = e.buffer.text();
            let (byte, s) = insert_at(&text, insert);
            let at = e.buffer.rope().byte_to_char(byte);
            let rects = e.apply_edits_keeping_caret(vec![(at..at, s)]);
            for r in rects {
                tree.invalidate(r);
            }
            return;
        }
        let path: PathBuf = insert.path.clone();
        let Ok(text) = std::fs::read_to_string(&path) else {
            self.notice = Some(format!("Can't read {}", path.display()));
            return;
        };
        let (byte, s) = insert_at(&text, insert);
        let new = format!("{}{s}{}", &text[..byte], &text[byte..]);
        if let Err(e) = std::fs::write(&path, new) {
            self.notice = Some(format!("Can't write {}: {e}", path.display()));
        }
    }

    #[cfg(test)]
    pub(crate) fn paste_dialog_for_tests(&mut self) -> Option<&mut ImportDialog> {
        self.paste_checks.dialog.as_mut().map(|(d, _)| d)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_go_at_line_starts_or_the_end() {
        let ins = |line: usize| FileInsert {
            path: PathBuf::new(),
            line,
            text: "x\n".into(),
        };
        let t = "a\nb\n";
        assert_eq!(insert_at(t, &ins(1)), (2, "x\n".into()));
        assert_eq!(insert_at(t, &ins(2)), (4, "x\n".into()));
        assert_eq!(insert_at(t, &ins(usize::MAX)), (4, "x\n".into()));
        assert_eq!(insert_at("a", &ins(usize::MAX)), (1, "\nx\n".into()));
        assert_eq!(insert_at("", &ins(3)), (0, "x\n".into()));
    }
}
