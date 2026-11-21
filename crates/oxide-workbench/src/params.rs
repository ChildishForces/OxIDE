//! Parameter Info (D-090): the signature of the call around the caret,
//! its current parameter in bold, in a small popup above the caret.
//!
//! Asked for with ⌘P, when `(` or `,` is typed, or when an accepted
//! completion inserts a call (`with_capacity(capacity)`); while it's open, every
//! edit or caret move asks again (the current parameter follows the
//! caret). It closes when the caret leaves the call (the server has no
//! signature there), on Escape, or when another editor becomes active.

use oxide_editor::EditorView;
use oxide_lsp::Signature;
use oxide_ui::kit::widgets::doc_popup;
use oxide_ui::kit::{Placement, WidgetId, WidgetTree};

use crate::analysis::Analysis;

#[derive(Default)]
pub struct ParamInfo {
    /// The popup, its editor, and what it shows.
    open: Option<(WidgetId, WidgetId, String)>,
    /// ⌘P asked for this editor.
    explicit: Option<WidgetId>,
    /// A completion inserted a call in this editor: ask as if `(` was
    /// typed.
    after_completion: Option<WidgetId>,
    /// (editor, version, caret) last seen.
    last: Option<(WidgetId, u64, usize)>,
}

/// The signatures as Markdown: each one in code, the current parameter
/// bold.
pub fn markdown(signatures: &[Signature]) -> String {
    let code = |s: &str| {
        if s.is_empty() {
            String::new()
        } else if s.contains('`') {
            format!("`` {s} ``")
        } else {
            format!("`{s}`")
        }
    };
    signatures
        .iter()
        .map(|sig| match sig.active.and_then(|a| sig.params.get(a)) {
            Some(r) => format!(
                "{}**{}**{}",
                code(&sig.label[..r.start]),
                code(&sig.label[r.clone()]),
                code(&sig.label[r.end..])
            ),
            None => code(&sig.label),
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

impl ParamInfo {
    /// ⌘P in `editor`, on the next frame.
    pub fn show_for(&mut self, editor: WidgetId) {
        self.explicit = Some(editor);
    }

    /// An accepted completion inserted a call in `editor`.
    pub fn after_completion(&mut self, editor: WidgetId) {
        self.after_completion = Some(editor);
    }

    pub fn close(&mut self, tree: &mut WidgetTree) {
        if let Some((popup, ..)) = self.open.take() {
            tree.close_overlay(popup);
        }
    }

    /// Ask when needed (`may_ask`: only right after the frame's edits
    /// reached the server, never on a wake in between) and show answers.
    /// Returns a status-bar message (⌘P outside a call).
    pub fn run(
        &mut self,
        tree: &mut WidgetTree,
        analysis: &mut Analysis,
        active: Option<WidgetId>,
        may_ask: bool,
    ) -> Option<String> {
        if let Some((popup, editor, _)) = &self.open
            && (!tree.is_overlay(*popup) || Some(*editor) != active)
        {
            self.close(tree); // Escape, a click elsewhere, another tab
        }
        let explicit = if may_ask { self.explicit.take() } else { None };
        let completed = if may_ask {
            self.after_completion.take()
        } else {
            None
        };
        if may_ask
            && let Some(editor) = active
            && let Some(e) = tree.get_mut_quiet::<EditorView>(editor)
        {
            let state = (editor, e.buffer.version, e.buffer.caret());
            let changed = self.last.replace(state).is_some_and(|l| l != state);
            // Just typed `(` or `,` (perhaps with spaces after it).
            let trigger = changed
                .then(|| {
                    let rope = e.buffer.rope();
                    let mut at = e.buffer.caret();
                    while at > 0 && rope.char(at - 1) == ' ' {
                        at -= 1;
                    }
                    (at > 0).then(|| rope.char(at - 1))
                })
                .flatten()
                .filter(|c| matches!(c, '(' | ','));
            if explicit == Some(editor)
                || completed == Some(editor)
                || (changed && self.open.is_some())
                || trigger.is_some()
            {
                let retrigger = self.open.is_some();
                if !analysis.signature_help(tree, editor, trigger, retrigger) && explicit.is_some()
                {
                    return Some("No language server for this file".into());
                }
            }
        }
        let (editor, signatures) = analysis.signature_result.take()?;
        if signatures.is_empty() {
            self.close(tree);
            return explicit.map(|_| "No parameters to show".to_string());
        }
        let md = markdown(&signatures);
        if self
            .open
            .as_ref()
            .is_some_and(|(_, e, m)| *e == editor && *m == md)
        {
            return None; // unchanged
        }
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let anchor = e.char_rect(e.buffer.caret());
        self.close(tree);
        let popup = doc_popup::show(tree, &md, None, None, anchor, Placement::Above);
        self.open = Some((popup, editor, md));
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_current_parameter_is_bold() {
        let label = "fn route(self, path: &str, r: R) -> Self".to_string();
        let sig = Signature {
            params: vec![15..25, 27..31],
            active: Some(1),
            documentation: None,
            label,
        };
        assert_eq!(
            markdown(&[sig]),
            "`fn route(self, path: &str, `**`r: R`**`) -> Self`"
        );
    }
}
