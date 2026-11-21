//! Hover documentation and Quick Documentation (D-085): the mouse resting
//! on a word for half a second, or F1 at the caret, asks the language
//! server and shows its Markdown in kit's `DocPopup` under the word.
//!
//! The popup closes when the text, caret or scroll changes, on Escape and
//! on a click elsewhere. Moving the mouse away closes it only after a
//! grace period, and never while the mouse is over it: the way from the
//! word to the popup crosses other words. Links in it work: web links open
//! in the browser, `file://` links in the editor.

use std::cell::RefCell;
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use oxide_editor::EditorView;
use oxide_render::Rect;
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

/// How long the mouse may be off both the word and the popup before a
/// hover popup closes.
const GRACE: Duration = Duration::from_millis(300);

struct Open {
    popup: WidgetId,
    editor: WidgetId,
    /// The word it's about (chars), for mouse hovers.
    word: Option<Range<usize>>,
    seen: Seen,
    /// Since when the mouse has been off the word and the popup.
    away_since: Option<Instant>,
}

#[derive(Default)]
pub struct Hover {
    open: Option<Open>,
    /// F1 asked for this editor.
    quick_doc: Option<WidgetId>,
    /// The request in flight: editor, char, source, word under the mouse.
    pending: Option<(WidgetId, usize, Source, Option<Range<usize>>)>,
    /// Links clicked in the popup.
    clicked: Rc<RefCell<Vec<String>>>,
    /// A `file://` link to open: path and line (from `#L12`).
    pub navigate: Option<(PathBuf, Option<u32>)>,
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
        for url in self.clicked.borrow_mut().drain(..) {
            if let Some(file) = url.strip_prefix("file://") {
                let (path, frag) = file.split_once('#').unwrap_or((file, ""));
                let line = frag
                    .strip_prefix('L')
                    .and_then(|l| l.split('-').next()?.parse::<u32>().ok())
                    .map(|l| l.saturating_sub(1));
                self.navigate = Some((PathBuf::from(path), line));
            } else if !oxide_ui::open_url(&url) {
                return Some(format!("Can't open {url}"));
            }
        }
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
        let clicked = self.clicked.clone();
        let on_link: doc_popup::OnLink =
            Rc::new(move |u: &str| clicked.borrow_mut().push(u.into()));
        let popup = doc_popup::show(
            tree,
            &markdown,
            Some(styler),
            Some(on_link),
            anchor,
            Placement::Below,
        );
        self.open = Some(Open {
            popup,
            editor,
            word: (source == Source::Mouse).then_some(word).flatten(),
            seen,
            away_since: None,
        });
        None
    }

    fn close_if_stale(&mut self, tree: &mut WidgetTree) {
        let Some(o) = &self.open else { return };
        if !tree.is_overlay(o.popup) {
            self.open = None; // Escape or a click elsewhere
            return;
        }
        let popup = o.popup;
        let over_popup = tree.hovered() == Some(popup);
        let (changed, off_word) = match tree.get_mut_quiet::<EditorView>(o.editor) {
            None => (true, true),
            Some(e) => (
                Seen::of(e) != o.seen,
                o.word
                    .as_ref()
                    .is_some_and(|w| e.hovered_word().as_ref() != Some(w)),
            ),
        };
        if changed {
            self.close(tree);
            return;
        }
        let o = self.open.as_mut().unwrap();
        if over_popup || !off_word {
            o.away_since = None;
            return;
        }
        // Off the word and the popup: close after the grace period, waking
        // then (a one-pixel repaint) in case nothing else happens.
        let now = Instant::now();
        let since = *o.away_since.get_or_insert(now);
        if now.duration_since(since) >= GRACE {
            self.close(tree);
        } else {
            let f = tree.frame(popup);
            tree.invalidate_at(Rect::new(f.x, f.y, 1.0, 1.0), since + GRACE);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_ui::kit::widgets::Panel;

    /// An editor and a hover popup about its first word.
    fn setup() -> (WidgetTree, WidgetId, Hover) {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Default::default()));
        tree.set_root(root);
        let editor = tree.add_child(
            root,
            EditorView::new("let value = other_name;\n", None, Box::new(|_| Vec::new())),
        );
        tree.layout((800.0, 600.0), 1.0, &mut oxide_render::TextSystem::new());
        let e = tree.get_mut_quiet::<EditorView>(editor).unwrap();
        let word = e.hovered_word();
        let seen = Seen::of(e);
        let anchor = e.char_rect(4);
        let popup = doc_popup::show(&mut tree, "Docs.", None, None, anchor, Placement::Below);
        tree.layout((800.0, 600.0), 1.0, &mut oxide_render::TextSystem::new());
        let hover = Hover {
            open: Some(Open {
                popup,
                editor,
                word: word.or(Some(4..9)),
                seen,
                away_since: None,
            }),
            ..Default::default()
        };
        (tree, editor, hover)
    }

    fn word_x(tree: &mut WidgetTree, editor: WidgetId, char: usize) -> (f32, f32) {
        let r = tree
            .get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .char_rect(char);
        (r.x + 2.0, r.y + r.h / 2.0)
    }

    #[test]
    fn moving_away_closes_only_after_the_grace_period() {
        let (mut tree, editor, mut hover) = setup();
        let p = word_x(&mut tree, editor, 6);
        tree.mouse_moved(p); // on `value`
        hover.close_if_stale(&mut tree);
        assert!(hover.open.is_some());
        // Across another word, on the way to the popup: still open.
        let other = word_x(&mut tree, editor, 14);
        tree.mouse_moved(other);
        hover.close_if_stale(&mut tree);
        let o = hover.open.as_mut().expect("grace");
        assert!(o.away_since.is_some());
        // Into the popup: the clock stops.
        let f = tree.frame(o.popup);
        tree.mouse_moved((f.x + 5.0, f.y + 5.0));
        hover.close_if_stale(&mut tree);
        assert!(
            hover.open.as_ref().unwrap().away_since.is_none(),
            "over the popup"
        );
        // Away for longer than the grace period: closed.
        tree.mouse_moved(other);
        hover.close_if_stale(&mut tree);
        hover.open.as_mut().unwrap().away_since = Some(Instant::now() - GRACE);
        hover.close_if_stale(&mut tree);
        assert!(hover.open.is_none());
    }

    #[test]
    fn typing_closes_at_once() {
        let (mut tree, editor, mut hover) = setup();
        tree.get_mut_quiet::<EditorView>(editor)
            .unwrap()
            .buffer
            .insert("x");
        hover.close_if_stale(&mut tree);
        assert!(hover.open.is_none());
    }
}
