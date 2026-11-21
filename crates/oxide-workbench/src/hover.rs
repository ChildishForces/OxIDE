//! Hover documentation and Quick Documentation (D-085): the mouse resting
//! on a word for half a second, or F1 at the caret, asks the language
//! server and shows its Markdown in kit's `DocPopup` under the word.
//!
//! The popup closes when the text, caret or scroll changes, when the mouse
//! moves to another word (not into the popup: leaving the editor keeps the
//! word), on Escape and on a click elsewhere.

use std::ops::Range;
use std::time::Instant;

use oxide_editor::EditorView;
use oxide_ui::kit::widgets::{CodeStyler, doc_popup};
use oxide_ui::kit::{Placement, WidgetId, WidgetTree};

use crate::analysis::Analysis;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    /// The mouse rested on a word.
    Mouse,
    /// Quick Documentation (F1) at the caret.
    Caret,
}

/// What the editor looked like when the popup opened.
#[derive(Clone, Debug, PartialEq)]
struct Seen {
    version: u64,
    caret: usize,
    scroll: (f32, f32),
}

impl Seen {
    fn of(e: &EditorView) -> Self {
        Self {
            version: e.buffer.version,
            caret: e.buffer.caret(),
            scroll: (e.scroll_x, e.scroll_y),
        }
    }
}

struct Open {
    popup: WidgetId,
    editor: WidgetId,
    /// The word it's about (chars), for mouse hovers.
    word: Option<Range<usize>>,
    seen: Seen,
}

#[derive(Default)]
pub struct Hover {
    open: Option<Open>,
    /// F1 asked for this editor.
    quick_doc: Option<WidgetId>,
    /// The request in flight: editor, char, source, word under the mouse.
    pending: Option<(WidgetId, usize, Source, Option<Range<usize>>)>,
}

impl Hover {
    /// Quick Documentation at `editor`'s caret, on the next frame.
    pub fn quick_doc(&mut self, editor: WidgetId) {
        self.quick_doc = Some(editor);
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some(o) = self.open.take() {
            tree.close_overlay(o.popup);
        }
    }

    /// Each frame, after the analysis sync: close a stale popup, ask for
    /// docs, and show answers. Returns a message for the status bar (F1
    /// on nothing).
    pub fn run(
        &mut self,
        tree: &mut WidgetTree,
        analysis: &mut Analysis,
        styler: &CodeStyler,
        active: Option<WidgetId>,
    ) -> Option<String> {
        self.close_if_stale(tree);
        // Ask.
        if let Some(editor) = self.quick_doc.take()
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
        {
            // Right after a word (having just typed it) counts as on it.
            let caret = e.buffer.caret();
            let rope = e.buffer.rope();
            let is_word = |c: char| c.is_alphanumeric() || c == '_';
            let at = if caret < rope.len_chars() && is_word(rope.char(caret)) {
                caret
            } else {
                caret.saturating_sub(1)
            };
            if !analysis.hover(tree, editor, at) {
                return Some("No language server for this file".into());
            }
            self.pending = Some((editor, at, Source::Caret, None));
        } else if let Some(editor) = active
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
            && let Some(at) = e.hover_request(Instant::now())
        {
            let word = e.hovered_word();
            if analysis.hover(tree, editor, at) {
                self.pending = Some((editor, at, Source::Mouse, word));
            }
        }
        // Show.
        let (editor, at, markdown, range) = analysis.hover_result.take()?;
        let (want_editor, want_at, source, word) = self.pending.take()?;
        if (editor, at) != (want_editor, want_at) {
            return None;
        }
        let Some(markdown) = markdown else {
            return (source == Source::Caret).then(|| "No documentation found".to_string());
        };
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        // The mouse moved on while we asked.
        if source == Source::Mouse && e.hovered_word() != word {
            return None;
        }
        let seen = Seen::of(e);
        let anchor = e.char_rect(range.map_or(at, |r| r.start));
        self.close(tree);
        let popup = doc_popup::show(tree, &markdown, Some(styler), anchor, Placement::Below);
        self.open = Some(Open {
            popup,
            editor,
            word: (source == Source::Mouse).then_some(word).flatten(),
            seen,
        });
        None
    }

    fn close_if_stale(&mut self, tree: &mut WidgetTree) {
        let Some(o) = &self.open else { return };
        if !tree.is_overlay(o.popup) {
            self.open = None; // Escape or a click elsewhere
            return;
        }
        let stale = match tree.get_mut_quiet::<EditorView>(o.editor) {
            None => true,
            Some(e) => {
                Seen::of(e) != o.seen
                    || o.word
                        .as_ref()
                        .is_some_and(|w| e.hovered_word().as_ref() != Some(w))
            }
        };
        if stale {
            self.close(tree);
        }
    }
}
