//! The completion lookup (IntelliJ's popup under the caret), fed by any
//! source: a language server via the workbench (D-076). Arrows and Enter
//! go to the popup (it takes keys first); typing keeps editing.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_render::Rect;
use oxide_ui::kit::widgets::{Popup, PopupItem, PopupList};
use oxide_ui::kit::{OverlayOptions, WidgetId, WidgetTree};

#[derive(Default)]
pub struct Completion {
    /// The open popup and its list.
    open: Option<(WidgetId, WidgetId)>,
    /// Text to insert for each shown item.
    shown: Rc<RefCell<Vec<String>>>,
    /// Where the typed prefix starts (char index).
    prefix_start: Rc<Cell<usize>>,
    /// Set by accept so the edit it makes doesn't reopen the popup.
    just_accepted: Rc<Cell<bool>>,
    /// (editor, buffer version, caret) last seen.
    last: Option<(WidgetId, u64, usize)>,
}

impl Completion {
    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, _)) = self.open.take() {
            tree.close_overlay(popup);
        }
    }

    /// What the user just did in `editor`: `None` = nothing changed,
    /// `Some(true)` = typed, `Some(false)` = only moved (the popup closes).
    pub fn changed(&mut self, tree: &mut WidgetTree, editor_id: WidgetId) -> Option<bool> {
        if let Some((popup, _)) = self.open
            && !tree.is_overlay(popup)
        {
            self.open = None; // closed itself (Escape, accept, outside click)
        }
        let editor = tree.get_mut_quiet::<EditorView>(editor_id)?;
        let state = (editor_id, editor.buffer.version, editor.buffer.caret());
        let last = self.last.replace(state);
        let (last_editor, last_version, last_caret) = last?;
        if last_editor != editor_id {
            self.close(tree); // switched tabs
            return None;
        }
        if (last_version, last_caret) == (state.1, state.2) {
            return None;
        }
        let typed = state.1 != last_version;
        if !typed || self.just_accepted.replace(false) {
            self.close(tree);
            return Some(false);
        }
        Some(true)
    }

    /// Show (or update, or close if empty) the popup: `items` are
    /// (label, detail, text to insert), anchored at `start`, the first char
    /// of the typed prefix (`prefix_len` chars are highlighted).
    pub fn present(
        &mut self,
        tree: &mut WidgetTree,
        editor_id: WidgetId,
        start: usize,
        prefix_len: usize,
        items: Vec<(String, String, String)>,
    ) {
        if items.is_empty() {
            self.close(tree);
            return;
        }
        *self.shown.borrow_mut() = items.iter().map(|i| i.2.clone()).collect();
        let items: Vec<PopupItem> = items
            .into_iter()
            .map(|(label, detail, _)| PopupItem { label, detail })
            .collect();
        self.prefix_start.set(start);
        let Some(editor) = tree.get_mut_quiet::<EditorView>(editor_id) else {
            return;
        };
        let cell = editor.char_rect(start);
        // Anchor at the start of the word: the popup stays put while typing.
        let anchor = Rect::new(cell.x - 8.0, cell.y, cell.w, cell.h);
        match self.open {
            Some((popup, list)) => {
                if let Some(l) = tree.get_mut::<PopupList>(list) {
                    l.set_items(items, prefix_len);
                }
                tree.move_overlay(popup, anchor);
            }
            None => {
                let popup = tree.show_overlay(
                    Popup::default(),
                    anchor,
                    OverlayOptions {
                        takes_keys_first: true,
                        ..Default::default()
                    },
                );
                let (shown, start, accepted) = (
                    self.shown.clone(),
                    self.prefix_start.clone(),
                    self.just_accepted.clone(),
                );
                let mut list = PopupList::new(items, prefix_len).on_accept(move |cx, i| {
                    let Some(insert) = shown.borrow().get(i).cloned() else {
                        return;
                    };
                    if let Some(e) = cx.widget_mut_quiet::<EditorView>(editor_id) {
                        let caret = e.buffer.caret();
                        for r in e.replace_chars(start.get()..caret, &insert) {
                            cx.invalidate(r);
                        }
                        accepted.set(true);
                    }
                });
                list.overlay = Some(popup);
                let list = tree.add_child(popup, list);
                self.open = Some((popup, list));
            }
        }
    }
}
