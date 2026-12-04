//! The completion lookup (IntelliJ's popup under the caret), fed by any
//! source: a language server via the workbench (D-076, D-083). Arrows and
//! Enter go to the popup (it takes keys first); typing keeps editing.
//!
//! An accepted item makes the edits its source asked for: its own text
//! (a snippet with tab stops, or plain), over the range it names extended
//! to the caret (anything typed since the request), plus other edits such
//! as an import, all as one undo step.

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_render::{Color, Rect};
use oxide_ui::kit::widgets::{CodeStyler, Popup, PopupItem, PopupList, doc_popup};
use oxide_ui::kit::{OverlayOptions, WidgetId, WidgetTree};
use oxide_ui::theme;

/// What accepting an item does.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// Replaced (chars, in the text the item was computed for); its end
    /// grows to the caret on accept.
    pub range: Range<usize>,
    pub text: String,
    pub snippet: bool,
    /// Other edits (chars, same text), e.g. adding a `use`.
    pub others: Vec<(Range<usize>, String)>,
    /// The item as the server sent it, if its other edits come later
    /// (resolved after accepting: an auto-import).
    pub resolve: Option<serde_json::Value>,
    /// Completion opens again once it's in (D-685).
    pub retrigger: bool,
    /// Put into other files once it's in (S23).
    pub files: Vec<crate::profile::FileInsert>,
}

/// An accepted item whose other edits are still to come: editor, the item,
/// the buffer version after accepting, and where the completion went in
/// (chars).
pub type Resolve = (WidgetId, serde_json::Value, u64, usize);

/// One row of the lookup.
#[derive(Clone, Debug)]
pub struct Entry {
    pub label: String,
    /// Matched bytes of `label`.
    pub matches: Vec<Range<usize>>,
    /// Muted after the label (`(…)`, an import's origin).
    pub label_detail: String,
    /// Right-aligned (a type).
    pub detail: String,
    /// LSP `CompletionItemKind`.
    pub kind: Option<u32>,
    /// Markdown, shown beside the lookup for the selected item.
    pub documentation: Option<String>,
    pub choice: Choice,
    /// Struck through (S25).
    pub deprecated: bool,
}

#[derive(Default)]
pub struct Completion {
    /// The open popup and its list.
    open: Option<(WidgetId, WidgetId)>,
    /// What each shown item does.
    shown: Rc<RefCell<Vec<Choice>>>,
    /// Set by accept so the edit it makes doesn't reopen the popup.
    just_accepted: Rc<Cell<bool>>,
    /// Accepted items to resolve (their imports).
    pub to_resolve: Rc<RefCell<Vec<Resolve>>>,
    /// Accepted items' inserts into other files (S23), for the workbench.
    pub file_inserts: Rc<RefCell<Vec<crate::profile::FileInsert>>>,
    /// The editor an accepted item inserted a call into (its text has a
    /// `(`): Parameter Info opens there.
    accepted_call: Rc<Cell<Option<WidgetId>>>,
    /// The editor an accepted item asks completion to open again in (a
    /// folder of a path, D-685).
    accepted_retrigger: Rc<Cell<Option<WidgetId>>>,
    /// (editor, buffer version, caret) last seen.
    last: Option<(WidgetId, u64, usize)>,
    /// Each shown item's documentation (with its signature on top).
    docs: Vec<Option<String>>,
    /// The documentation popup beside the lookup: popup, and the item.
    doc: Option<(WidgetId, usize)>,
    /// The document's language (its code blocks' fence), e.g. `rust`.
    pub language: String,
}

impl Completion {
    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, _)) = self.open.take() {
            tree.close_overlay(popup);
        }
        self.close_doc(tree);
    }

    fn close_doc(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, _)) = self.doc.take() {
            tree.close_overlay(popup);
        }
    }

    /// Each frame: show the selected item's documentation beside the
    /// lookup (D-090), or hide it. It never takes keys: arrows and Enter
    /// stay with the lookup.
    pub fn sync_docs(&mut self, tree: &mut WidgetTree, styler: &CodeStyler) {
        let Some((popup, list)) = self.open else {
            self.close_doc(tree);
            return;
        };
        if !tree.is_overlay(popup) {
            self.open = None;
            self.close_doc(tree);
            return;
        }
        let Some(selected) = tree.get_mut_quiet::<PopupList>(list).map(|l| l.selected) else {
            return;
        };
        if self.doc.is_some_and(|(_, i)| i == selected) {
            return;
        }
        self.close_doc(tree);
        let Some(Some(md)) = self.docs.get(selected) else {
            return;
        };
        let doc = doc_popup::show_passive(tree, md, Some(styler), popup);
        self.doc = Some((doc, selected));
    }

    /// The item chosen in the lookup, while it shows.
    pub fn selected(&self, tree: &mut WidgetTree) -> Option<usize> {
        let (popup, list) = self.open?;
        if !tree.is_overlay(popup) {
            return None;
        }
        tree.get_mut_quiet::<PopupList>(list).map(|l| l.selected)
    }

    /// Whether the lookup is showing.
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The editor an accepted item just inserted a call into, once.
    pub fn take_accepted_call(&mut self) -> Option<WidgetId> {
        self.accepted_call.take()
    }

    /// The editor an accepted item asked completion to open again in,
    /// once.
    pub fn take_retrigger(&mut self) -> Option<WidgetId> {
        self.accepted_retrigger.take()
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
        let state = (editor_id, editor.buffer.version(), editor.buffer.caret());
        let last = self.last.replace(state);
        let (last_editor, last_version, last_caret) = last?;
        if last_editor != editor_id {
            self.close(tree); // switched tabs
            return None;
        }
        if (last_version, last_caret) == (state.1, state.2) {
            return None;
        }
        // Typed, not undone, pasted or edited for the user.
        let typed = state.1 != last_version && editor.buffer.typed();
        if !typed || self.just_accepted.replace(false) {
            self.close(tree);
            return Some(false);
        }
        Some(true)
    }

    /// An edit made for the user, not typed (an import arriving after a
    /// completion): don't take it as typing.
    pub fn edited_for_user(&mut self, tree: &mut WidgetTree, editor_id: WidgetId) {
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor_id) {
            self.last = Some((editor_id, e.buffer.version(), e.buffer.caret()));
        }
    }

    /// Show (or update, or close if empty) the popup under `anchor_char`
    /// (the start of the typed prefix): `entries` best first, `selected`
    /// the one to select.
    pub fn present(
        &mut self,
        tree: &mut WidgetTree,
        editor_id: WidgetId,
        anchor_char: usize,
        entries: Vec<Entry>,
        selected: usize,
    ) {
        if entries.is_empty() {
            self.close(tree);
            return;
        }
        *self.shown.borrow_mut() = entries.iter().map(|e| e.choice.clone()).collect();
        self.docs = entries
            .iter()
            .map(|e| {
                let docs = e.documentation.as_ref().filter(|d| !d.trim().is_empty())?;
                Some(if e.detail.is_empty() {
                    docs.clone()
                } else {
                    format!("```{}\n{}\n```\n\n{docs}", self.language, e.detail)
                })
            })
            .collect();
        // New items: the preview follows the selection afresh.
        self.close_doc(tree);
        let items: Vec<PopupItem> = entries
            .into_iter()
            .map(|e| PopupItem {
                badge: e.kind.map(kind_badge),
                label: e.label,
                matches: e.matches,
                label_detail: e.label_detail,
                detail: e.detail,
                icon: None,
                hint: String::new(),
                inline: Vec::new(),
                submenu: false,
                deprecated: e.deprecated,
            })
            .collect();
        let Some(editor) = tree.get_mut_quiet::<EditorView>(editor_id) else {
            return;
        };
        let cell = editor.char_rect(anchor_char);
        // Anchor at the start of the word: the popup stays put while typing
        // (left of it by the badge, so labels line up with the text).
        let anchor = Rect::new(cell.x - 30.0, cell.y, cell.w, cell.h);
        match self.open {
            Some((popup, list)) => {
                if let Some(l) = tree.get_mut::<PopupList>(list) {
                    l.set_items(items, 0);
                    l.set_selected(selected);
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
                let inserts = self.file_inserts.clone();
                let (shown, accepted, resolve, call, again) = (
                    self.shown.clone(),
                    self.just_accepted.clone(),
                    self.to_resolve.clone(),
                    self.accepted_call.clone(),
                    self.accepted_retrigger.clone(),
                );
                let mut list = PopupList::new(items, 0).on_accept(move |cx, i| {
                    let Some(c) = shown.borrow().get(i).cloned() else {
                        return;
                    };
                    if let Some(e) = cx.widget_mut_quiet::<EditorView>(editor_id) {
                        let caret = e.buffer.caret();
                        let range = c.range.start..caret.max(c.range.end);
                        let start = range.start;
                        let rects = e.apply_completion(range, &c.text, c.snippet, c.others);
                        let version = e.buffer.version();
                        for r in rects {
                            cx.invalidate(r);
                        }
                        accepted.set(true);
                        if c.retrigger {
                            again.set(Some(editor_id));
                        } else if c.text.contains('(') {
                            call.set(Some(editor_id));
                        }
                        if let Some(item) = c.resolve {
                            resolve.borrow_mut().push((editor_id, item, version, start));
                        }
                        inserts.borrow_mut().extend(c.files);
                    }
                });
                list.set_selected(selected);
                list.overlay = Some(popup);
                let list = tree.add_child(popup, list);
                self.open = Some((popup, list));
            }
        }
    }
}

/// A badge for an LSP `CompletionItemKind`.
pub fn kind_badge(kind: u32) -> (char, Color) {
    let purple = theme::syntax_fg("constant");
    match kind {
        2 => ('m', theme::syntax_fg("function")),
        3 | 4 => ('f', theme::syntax_fg("function")),
        5 | 10 => ('p', purple),
        6 => ('v', theme::TEXT_MUTED.get()),
        7 | 22 => ('C', theme::syntax_fg("type")),
        8 => ('I', theme::syntax_fg("type")),
        9 => ('M', theme::DIRECTORY.get()),
        13 => ('E', theme::syntax_fg("type")),
        14 => ('k', theme::syntax_fg("keyword")),
        15 => ('s', theme::syntax_fg("string")),
        20 => ('e', purple),
        21 => ('c', purple),
        25 => ('T', theme::syntax_fg("type")),
        _ => ('·', theme::TEXT_MUTED.get()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An item that asks for completion again (a folder in a path, D-685)
    /// says so once it's accepted.
    #[test]
    fn an_accepted_folder_asks_again() {
        let mut tree = WidgetTree::new();
        let editor = tree.add(EditorView::new("[a](do", None, Box::new(|_| Vec::new())));
        tree.set_root(editor);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((600.0, 400.0), 1.0, &mut text);
        tree.set_focus(Some(editor));
        tree.get_mut::<EditorView>(editor)
            .unwrap()
            .buffer
            .set_caret(6, false);
        let mut c = Completion::default();
        let entry = |retrigger| Entry {
            label: "docs".into(),
            matches: Vec::new(),
            label_detail: String::new(),
            detail: String::new(),
            kind: Some(19),
            documentation: None,
            choice: Choice {
                range: 4..6,
                text: "docs/".into(),
                snippet: false,
                others: Vec::new(),
                resolve: None,
                retrigger,
                files: Vec::new(),
            },
            deprecated: false,
        };
        c.present(&mut tree, editor, 4, vec![entry(true)], 0);
        assert!(
            tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE)
                .is_some()
        );
        assert_eq!(
            tree.get_mut::<EditorView>(editor).unwrap().buffer.text(),
            "[a](docs/"
        );
        assert_eq!(c.take_retrigger(), Some(editor));
        assert_eq!(c.take_retrigger(), None);
        assert_eq!(c.take_accepted_call(), None);
    }
}
