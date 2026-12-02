//! Notes on an agent's changes (S11, D-697), as Air's review: in a diff
//! opened by Review Code (or a file's review from the Changes sidebar),
//! a click on a line number of the new side, or Add Note on the toolbar
//! (the caret's line or the selected lines), asks for a note on that
//! code: a question, or what to change. Notes show as icons in the
//! gutter (their text as the icon's tooltip; a click edits or deletes
//! one). **Finish & Attach Notes** attaches them all to the chat whose
//! changes these are, each with its code, and focuses its prompt: they go
//! with the next prompt, and the loop repeats.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_ui::kit::widgets::{Button, ButtonSize, Dialog, Label, Panel, TextField};
use oxide_ui::kit::{WidgetId, WidgetTree};

use crate::Workbench;
use crate::agents::Attachment;

/// A note waiting to be attached.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ReviewNote {
    pub chat: usize,
    pub path: PathBuf,
    /// 1-based, inclusive.
    pub lines: (usize, usize),
    pub code: String,
    pub text: String,
}

/// A review's toolbar click: the diff (its container) and which.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ReviewClick {
    AddNote(WidgetId),
    Finish(WidgetId),
}

/// The note being written: its dialog, the text, what it's on, and the
/// note it replaces (editing).
pub(crate) struct NoteDialog {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    text: Rc<RefCell<String>>,
    note: ReviewNote,
    editing: Option<usize>,
}

/// The lines (0-based, inclusive) a note on `line` covers: the selection
/// if it takes in that line, else the line.
fn note_lines(e: &EditorView, line: Option<usize>) -> (usize, usize) {
    let r = e.buffer.selected_range();
    let (first, _) = e.buffer.char_to_line_col(r.start);
    let (mut last, col) = e.buffer.char_to_line_col(r.end);
    if col == 0 && last > first {
        last -= 1;
    }
    let caret = e.buffer.char_to_line_col(e.buffer.caret()).0;
    match line {
        Some(l) if !r.is_empty() && (first..=last).contains(&l) => (first, last),
        Some(l) => (l, l),
        None if !r.is_empty() => (first, last),
        None => (caret, caret),
    }
}

impl Workbench {
    /// Make diff `k` a review of chat `chat`'s changes: its notes'
    /// buttons in the toolbar.
    pub(crate) fn make_review(&mut self, tree: &mut WidgetTree, k: usize, chat: usize) {
        let Some(tab) = self.diffs.get(k) else { return };
        if tab.review.is_some() {
            return;
        }
        let (bar, container) = (tab.bar, tab.container);
        let r = self.review_clicks.clone();
        let add = tree.add_child(
            bar,
            Button::new("Add Note")
                .size(ButtonSize::Compact)
                .outlined()
                .on_click(move |_| r.borrow_mut().push(ReviewClick::AddNote(container))),
        );
        let r = self.review_clicks.clone();
        let finish = tree.add_child(
            bar,
            Button::new("Finish & Attach Notes")
                .size(ButtonSize::Compact)
                .on_click(move |_| r.borrow_mut().push(ReviewClick::Finish(container))),
        );
        if let Some(b) = tree.get_mut::<Button>(finish) {
            b.set_enabled(false);
        }
        self.diffs[k].review = Some((chat, add, finish));
        self.notes_shown = None;
    }

    /// The most recently opened diff of `path`, made a review of the chat
    /// that changed it.
    pub(crate) fn review_last_diff(&mut self, tree: &mut WidgetTree, path: &Path) {
        let Some(chat) = self.agents.chat_for_change(path) else {
            return;
        };
        if let Some(k) = self
            .diffs
            .iter()
            .rposition(|d| d.file.as_deref() == Some(path))
        {
            self.make_review(tree, k, chat);
        }
    }

    fn open_note(&mut self, tree: &mut WidgetTree, note: ReviewNote, editing: Option<usize>) {
        let text: Rc<RefCell<String>> = Rc::new(RefCell::new(note.text.clone()));
        let t2 = text.clone();
        let initial = note.text.clone();
        let code = note.code.clone();
        let content: oxide_ui::kit::widgets::DialogContent = Box::new(move |tree, body| {
            let excerpt: Vec<&str> = code.lines().take(6).collect();
            let more = code.lines().count() > 6;
            let quote = tree.add_child(
                body,
                Panel::new(crate::mcp_pages::column(2.0))
                    .background(oxide_ui::theme::CARD)
                    .rounded(6.0),
            );
            for l in excerpt {
                tree.add_child(
                    quote,
                    Label::new(if l.is_empty() { " " } else { l })
                        .elide()
                        .color(oxide_ui::theme::UI_TEXT_SECONDARY),
                );
            }
            if more {
                tree.add_child(
                    quote,
                    Label::new("…").color(oxide_ui::theme::UI_TEXT_SUBTLE),
                );
            }
            let mut f = TextField::new("Ask why, or say what to change")
                .multiline()
                .max_lines(8)
                .width(460.0);
            f.set_text(initial);
            let id = tree.add_child(
                body,
                f.on_change(move |_, t| *t2.borrow_mut() = t.to_string()),
            );
            tree.set_focus(Some(id));
        });
        let name = note
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let at = if note.lines.0 == note.lines.1 {
            format!("{name}, line {}", note.lines.0)
        } else {
            format!("{name}, lines {}-{}", note.lines.0, note.lines.1)
        };
        let agent = self
            .agents
            .agent_name_of(note.chat)
            .unwrap_or_else(|| "the agent".into());
        let first = format!("On {at}: sent to {agent} with your next prompt.");
        let buttons: &[&str] = if editing.is_some() {
            &["Save", "Delete", "Cancel"]
        } else {
            &["Add Note", "Cancel"]
        };
        let cancel = buttons.len() - 1;
        let (overlay, choice) = Dialog::show_with(
            tree,
            if editing.is_some() {
                "Edit Note"
            } else {
                "Add Note for the Agent"
            },
            &[&first],
            Some(content),
            buttons,
            0,
            cancel,
        );
        self.note_dialog = Some(NoteDialog {
            overlay,
            choice,
            text,
            note,
            editing,
        });
    }

    /// A note on `line` (0-based; `None`: the caret's or selection's) of
    /// review diff `k`'s new side: a new one, or the one there edited.
    fn note_at(&mut self, tree: &mut WidgetTree, k: usize, line: Option<usize>) {
        let Some(tab) = self.diffs.get(k) else { return };
        let (Some((chat, ..)), Some(path)) = (tab.review, tab.file.clone()) else {
            return;
        };
        let right = tab.panes()[1];
        let Some(e) = tree.get_mut_quiet::<EditorView>(right) else {
            return;
        };
        let (first, last) = note_lines(e, line);
        if let Some(i) = self
            .review_notes
            .iter()
            .position(|n| n.path == path && (n.lines.0..=n.lines.1).contains(&(first + 1)))
            && (line.is_some() || first == last)
        {
            let n = self.review_notes[i].clone();
            return self.open_note(tree, n, Some(i));
        }
        let text = e.buffer.text();
        let code: Vec<&str> = text.lines().skip(first).take(last + 1 - first).collect();
        let note = ReviewNote {
            chat,
            path,
            lines: (first + 1, last + 1),
            code: code.join("\n"),
            text: String::new(),
        };
        self.open_note(tree, note, None);
    }

    /// Each frame while reviews are open: toolbar clicks, gutter clicks,
    /// the note dialog, and the notes' icons.
    pub(crate) fn run_review_notes(&mut self, tree: &mut WidgetTree) {
        if let Some(d) = &self.note_dialog {
            let (overlay, choice) = (d.overlay, d.choice.get());
            let done = match choice {
                None if tree.is_overlay(overlay) => false,
                None => {
                    self.note_dialog = None;
                    true
                }
                Some(c) => {
                    tree.close_overlay(overlay);
                    let d = self.note_dialog.take().expect("a dialog");
                    let text = d.text.borrow().trim().to_string();
                    let deleting = d.editing.is_some() && c == 1;
                    let saving = c == 0 && !text.is_empty();
                    match d.editing {
                        Some(i) if i < self.review_notes.len() && (deleting || saving) => {
                            if deleting {
                                self.review_notes.remove(i);
                            } else {
                                self.review_notes[i].text = text;
                            }
                        }
                        None if saving => self.review_notes.push(ReviewNote { text, ..d.note }),
                        _ => {}
                    }
                    true
                }
            };
            if done {
                self.notes_shown = None;
            }
        }
        if self.diffs.iter().all(|d| d.review.is_none()) {
            return;
        }
        let clicks: Vec<ReviewClick> = self.review_clicks.borrow_mut().drain(..).collect();
        for c in clicks {
            match c {
                ReviewClick::AddNote(container) => {
                    if let Some(k) = self.diffs.iter().position(|d| d.container == container)
                        && self.note_dialog.is_none()
                    {
                        self.note_at(tree, k, None);
                    }
                }
                ReviewClick::Finish(container) => {
                    let Some(tab) = self.diffs.iter().find(|d| d.container == container) else {
                        continue;
                    };
                    let Some((chat, ..)) = tab.review else {
                        continue;
                    };
                    let notes: Vec<ReviewNote> = self
                        .review_notes
                        .extract_if(.., |n| n.chat == chat)
                        .collect();
                    if notes.is_empty() {
                        continue;
                    }
                    let all = notes
                        .into_iter()
                        .map(|n| Attachment::Note {
                            path: n.path,
                            lines: n.lines,
                            code: n.code,
                            text: n.text,
                        })
                        .collect();
                    self.notes_shown = None;
                    for e in self.agents.attach_and_show(tree, chat, all) {
                        self.agent_effect(tree, e);
                    }
                }
            }
        }
        // Clicks on the new side's line numbers and on notes' icons.
        for k in 0..self.diffs.len() {
            if self.diffs[k].review.is_none() || self.note_dialog.is_some() {
                continue;
            }
            let right = self.diffs[k].panes()[1];
            let Some(e) = tree.get_mut_quiet::<EditorView>(right) else {
                continue;
            };
            let gutter = e.take_gutter_clicks();
            let marks = e.take_marker_clicks();
            if let Some(line) = gutter.into_iter().next().map(|c| c.line) {
                self.note_at(tree, k, Some(line));
            } else if let Some((line, _)) = marks.into_iter().next() {
                self.note_at(tree, k, Some(line));
            }
        }
        // The notes' icons and the Finish buttons, when the notes change.
        let key: Vec<(usize, PathBuf, (usize, usize), String)> = self
            .review_notes
            .iter()
            .map(|n| (n.chat, n.path.clone(), n.lines, n.text.clone()))
            .collect();
        if self.notes_shown.as_ref() == Some(&key) {
            return;
        }
        self.notes_shown = Some(key);
        for tab in &self.diffs {
            let (Some((chat, _, finish)), Some(path)) = (tab.review, tab.file.as_ref()) else {
                continue;
            };
            let mine: Vec<&ReviewNote> = self
                .review_notes
                .iter()
                .filter(|n| &n.path == path)
                .collect();
            let markers = mine
                .iter()
                .map(|n| (n.lines.0 - 1, oxide_ui::icons::gutter_note().clone()))
                .collect();
            let tips = mine
                .iter()
                .map(|n| ((n.lines.0 - 1, 0), format!("Note: {}", n.text)))
                .collect();
            let right = tab.panes()[1];
            if let Some(e) = tree.get_mut_quiet::<EditorView>(right) {
                e.set_gutter_marker_tips(tips);
                let rects = e.set_gutter_markers(markers);
                for r in rects {
                    tree.invalidate(r);
                }
            }
            let n = self.review_notes.iter().filter(|x| x.chat == chat).count();
            if let Some(b) = tree.get_mut::<Button>(finish) {
                b.set_title(if n == 0 {
                    "Finish & Attach Notes".to_string()
                } else {
                    format!("Finish & Attach Notes ({n})")
                });
                b.set_enabled(n > 0);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_covers_the_selection_or_its_line() {
        let mut e = EditorView::new("a\nb\nc\nd\n", None, Box::new(|_| Vec::new()));
        assert_eq!(note_lines(&e, Some(2)), (2, 2));
        let from = e.buffer.line_col_to_char(1, 0);
        let to = e.buffer.line_col_to_char(3, 0);
        e.select_range(from..to);
        assert_eq!(note_lines(&e, None), (1, 2));
        assert_eq!(note_lines(&e, Some(2)), (1, 2));
        assert_eq!(note_lines(&e, Some(3)), (3, 3));
    }

    /// A review's Add Note: the dialog on the caret's line, the note
    /// kept with its code, its icon's tooltip, edited, and taken by
    /// Finish & Attach Notes.
    #[test]
    fn notes_are_added_edited_and_finished() {
        let dir = std::env::temp_dir().join(format!("oxide-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.rs");
        std::fs::write(&file, "fn a() {}\nfn b() {}\n").unwrap();
        let mut tree = WidgetTree::new();
        let mut wb = Workbench::build(
            &mut tree,
            dir.clone(),
            Vec::new(),
            Box::new(|_| Box::new(|_| Vec::new())),
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        wb.open_diff(
            &mut tree,
            &file,
            "fn a() {}\n".into(),
            "Before the agent's edit",
        );
        let k = wb.diffs.len() - 1;
        wb.make_review(&mut tree, k, 0);
        assert!(wb.diffs[k].review.is_some());
        let container = wb.diffs[k].container;
        // The caret on line 2 of the agent's side.
        let right = wb.diffs[k].panes()[1];
        if let Some(e) = tree.get_mut_quiet::<EditorView>(right) {
            e.go_to(1, 0);
        }
        wb.review_clicks
            .borrow_mut()
            .push(ReviewClick::AddNote(container));
        wb.run_review_notes(&mut tree);
        let d = wb.note_dialog.as_ref().expect("the note's dialog");
        assert_eq!(d.note.lines, (2, 2));
        assert_eq!(d.note.code, "fn b() {}");
        *d.text.borrow_mut() = "Why a second function?".into();
        d.choice.set(Some(0));
        wb.run_review_notes(&mut tree);
        assert_eq!(wb.review_notes.len(), 1);
        assert_eq!(wb.review_notes[0].text, "Why a second function?");
        // Its icon's tooltip, and the Finish button counting it.
        let finish = wb.diffs[k].review.unwrap().2;
        assert_eq!(
            tree.get_mut_quiet::<Button>(finish).unwrap().title(),
            "Finish & Attach Notes (1)"
        );
        // Add Note on the same line edits it.
        wb.review_clicks
            .borrow_mut()
            .push(ReviewClick::AddNote(container));
        wb.run_review_notes(&mut tree);
        let d = wb.note_dialog.as_ref().expect("editing");
        assert_eq!(d.editing, Some(0));
        *d.text.borrow_mut() = "Rename it to c".into();
        d.choice.set(Some(0));
        wb.run_review_notes(&mut tree);
        assert_eq!(wb.review_notes[0].text, "Rename it to c");
        // Finish takes the chat's notes.
        wb.review_clicks
            .borrow_mut()
            .push(ReviewClick::Finish(container));
        wb.run_review_notes(&mut tree);
        assert!(wb.review_notes.is_empty());
        let a = Attachment::Note {
            path: file.clone(),
            lines: (2, 2),
            code: "fn b() {}".into(),
            text: "Rename it to c".into(),
        };
        assert_eq!(a.label(), "Note: a.rs:2");
        let b = a.block(true);
        let t = b["text"].as_str().unwrap();
        assert!(
            t.contains("line 2") && t.contains("fn b() {}") && t.ends_with("Rename it to c"),
            "{t}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn other_attachments_say_what_they_are() {
        let f = Attachment::Folder {
            path: "/p/src".into(),
            listing: "src/\n└── a.rs".into(),
        };
        assert_eq!(f.label(), "src/");
        assert!(f.block(true)["text"].as_str().unwrap().contains("└── a.rs"));
        let c = Attachment::Commit {
            id: "0123456789abcdef".into(),
            summary: "Fix the parser".into(),
            text: "diff --git a/x b/x".into(),
        };
        assert_eq!(c.label(), "01234567 Fix the parser");
        assert!(
            c.block(true)["text"]
                .as_str()
                .unwrap()
                .contains("```diff\ndiff --git")
        );
        let s = Attachment::Skill {
            name: "review".into(),
            path: "/h/.agent/skills/review/SKILL.md".into(),
        };
        assert_eq!(s.label(), "$review");
        assert!(
            s.block(true)["text"]
                .as_str()
                .unwrap()
                .starts_with("Use your skill `review`")
        );
    }

    #[test]
    fn skills_come_from_their_front_matter() {
        let dir = std::env::temp_dir().join(format!("oxide-skills-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("pdf")).unwrap();
        std::fs::create_dir_all(dir.join("plain")).unwrap();
        std::fs::create_dir_all(dir.join("empty")).unwrap();
        std::fs::write(
            dir.join("pdf/SKILL.md"),
            "---\nname: pdf-tools\ndescription: \"Read PDFs\"\n---\nBody",
        )
        .unwrap();
        std::fs::write(dir.join("plain/SKILL.md"), "No front matter").unwrap();
        let s = crate::agents::skills_in(&dir);
        assert_eq!(s.len(), 2);
        assert_eq!(
            (s[0].name.as_str(), s[0].description.as_str()),
            ("pdf-tools", "Read PDFs")
        );
        assert_eq!(
            (s[1].name.as_str(), s[1].description.as_str()),
            ("plain", "")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
