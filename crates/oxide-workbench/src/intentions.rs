//! ⌥Enter (D-095): IntelliJ's context actions at the caret, from the
//! language server's code actions.
//!
//! Order: quick fixes (for a problem) first, the server's preferred ones
//! leading, then refactorings and source actions in the server's order.
//! Ones the server marks disabled aren't listed.
//!
//! Choosing one applies its edit. The server may send that edit only when
//! asked (`codeAction/resolve`).

use std::cell::Cell;
use std::rc::Rc;

use oxide_lsp::CodeAction;
use oxide_render::{Color, Rect};
use oxide_ui::kit::widgets::{Popup, PopupItem, PopupList};
use oxide_ui::kit::{OverlayOptions, WidgetId, WidgetTree};

/// The open list: popup, editor, actions shown, the one chosen.
type List = (WidgetId, WidgetId, Vec<CodeAction>, Rc<Cell<Option<usize>>>);

#[derive(Default)]
pub struct Intentions {
    list: Option<List>,
}

fn is_fix(a: &CodeAction) -> bool {
    a.kind.as_deref().is_some_and(|k| k.starts_with("quickfix"))
}

/// The actions to list, in order.
pub fn order(mut actions: Vec<CodeAction>) -> Vec<CodeAction> {
    actions.retain(|a| a.disabled.is_none());
    // Stable: the server's order within each group.
    actions.sort_by_key(|a| (!is_fix(a), !a.preferred));
    actions
}

/// A badge: fixes red (IntelliJ's red bulb), refactorings amber, source
/// actions blue, others (generators: no kind) green.
fn badge(a: &CodeAction) -> (char, Color) {
    let kind = a.kind.as_deref().unwrap_or("");
    if is_fix(a) {
        ('!', oxide_ui::theme::ERROR.get())
    } else if kind.starts_with("refactor") {
        ('R', oxide_ui::theme::NOTICE.get())
    } else if kind.starts_with("source") {
        ('S', oxide_ui::theme::INFO.get())
    } else {
        ('+', oxide_ui::theme::POSITIVE.get())
    }
}

impl Intentions {
    /// List `actions` (already ordered) under the caret.
    pub fn show(
        &mut self,
        tree: &mut WidgetTree,
        editor: WidgetId,
        actions: Vec<CodeAction>,
        anchor: Rect,
    ) {
        self.close(tree);
        let items = actions
            .iter()
            .map(|a| PopupItem {
                label: a.title.clone(),
                badge: Some(badge(a)),
                ..Default::default()
            })
            .collect();
        let popup = tree.show_overlay(
            Popup::default(),
            anchor,
            OverlayOptions {
                takes_keys_first: true,
                ..Default::default()
            },
        );
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let c = chosen.clone();
        let mut list = PopupList::new(items, 0).on_accept(move |_, i| c.set(Some(i)));
        list.overlay = Some(popup);
        tree.add_child(popup, list);
        self.list = Some((popup, editor, actions, chosen));
    }

    /// The action chosen, once (closing the list), with its editor.
    pub fn chosen(&mut self, tree: &mut WidgetTree) -> Option<(WidgetId, CodeAction)> {
        let (popup, editor, actions, chosen) = self.list.as_ref()?;
        if let Some(i) = chosen.get() {
            let picked = actions.get(i).cloned().map(|a| (*editor, a));
            let popup = *popup;
            self.list = None;
            tree.close_overlay(popup);
            return picked;
        }
        if !tree.is_overlay(*popup) {
            self.list = None; // dismissed
        }
        None
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, ..)) = self.list.take() {
            tree.close_overlay(popup);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn action(title: &str, kind: &str, preferred: bool, disabled: bool) -> CodeAction {
        CodeAction {
            title: title.into(),
            kind: Some(kind.into()),
            preferred,
            disabled: disabled.then(|| "no".to_string()),
            edit: None,
            raw: serde_json::Value::Null,
        }
    }

    #[test]
    fn fixes_first_preferred_leading_disabled_dropped() {
        let ordered = order(vec![
            action("Extract", "refactor.extract", false, false),
            action("Qualify", "quickfix", false, false),
            action("Disabled", "refactor", false, true),
            action("Import", "quickfix", true, false),
            action("Inline", "refactor.inline", false, false),
        ]);
        let titles: Vec<_> = ordered.iter().map(|a| a.title.as_str()).collect();
        assert_eq!(titles, ["Import", "Qualify", "Extract", "Inline"]);
        assert_eq!(badge(&ordered[0]).0, '!');
        assert_eq!(badge(&ordered[2]).0, 'R');
    }
}
