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
use oxide_render::Rect;
use oxide_ui::kit::widgets::{CodeStyler, DocPopup, doc_popup};
use oxide_ui::kit::{Placement, WidgetId, WidgetTree};

use crate::analysis::Analysis;

pub struct ParamInfo {
    /// The popup, its editor, and what it shows.
    open: Option<(WidgetId, WidgetId, String)>,
    /// Where the open popup is anchored: it stays put while the caret
    /// moves along the same line (typing arguments), as in IntelliJ.
    anchor: Rect,
    /// ⌘P asked for this editor.
    explicit: Option<WidgetId>,
    /// A completion inserted a call in this editor: ask as if `(` was
    /// typed.
    after_completion: Option<WidgetId>,
    /// (editor, version, caret) last seen.
    last: Option<(WidgetId, u64, usize)>,
    /// Settings (S19): whether typing `(` or `,` opens it, and after how
    /// long; a typed trigger waiting out the delay (its editor, the
    /// character, when it's due).
    pub auto: bool,
    pub delay: std::time::Duration,
    pending: Option<(WidgetId, char, std::time::Instant)>,
}

impl Default for ParamInfo {
    fn default() -> Self {
        Self {
            open: None,
            anchor: Rect::default(),
            explicit: None,
            after_completion: None,
            last: None,
            auto: true,
            delay: std::time::Duration::ZERO,
            pending: None,
        }
    }
}

/// The signatures as Markdown: each one in code, the current parameter
/// bold. Compared to tell whether what's shown changed.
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

    /// An edit made for the user (a fix, an import), not typed: don't
    /// look for `(` or `,` in it.
    pub fn edited_for_user(&mut self, tree: &mut WidgetTree, editor: WidgetId) {
        if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
            self.last = Some((editor, e.buffer.version(), e.buffer.caret()));
        }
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
        styler: &CodeStyler,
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
            let state = (editor, e.buffer.version(), e.buffer.caret());
            let last = self.last.replace(state);
            let changed = last.is_some_and(|l| l != state);
            // Typed `(` or `,` since the last look: anywhere in what was
            // typed, since a fast typist's `(0` arrives in one frame.
            let mut trigger = last
                .filter(|&(le, lv, lc)| {
                    le == editor && lv != state.1 && lc < state.2 && e.buffer.typed()
                })
                .and_then(|(.., from)| typed_trigger(&e.buffer.rope(), from, state.2));
            // The settings (S19): not on typing; or after a delay.
            if self.open.is_none() && trigger.is_some() {
                if !self.auto {
                    trigger = None;
                } else if !self.delay.is_zero() {
                    let due = std::time::Instant::now() + self.delay;
                    self.pending = trigger.map(|c| (editor, c, due));
                    let r = e.char_rect(state.2);
                    tree.invalidate_at(r, due);
                    return None;
                }
            }
            if trigger.is_none()
                && let Some((pe, c, due)) = self.pending
                && std::time::Instant::now() >= due
            {
                self.pending = None;
                if pe == editor {
                    trigger = Some(c);
                }
            }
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
        let lines: Vec<_> = signatures
            .iter()
            .map(|sig| {
                let active = sig.active.and_then(|a| sig.params.get(a)).cloned();
                (sig.label.clone(), active)
            })
            .collect();
        if self
            .open
            .as_ref()
            .is_some_and(|(_, e, m)| *e == editor && *m == md)
        {
            return None; // unchanged
        }
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let mut anchor = e.char_rect(e.buffer.caret());
        if self.open.as_ref().is_some_and(|(_, e, _)| *e == editor) && self.anchor.y == anchor.y {
            anchor = self.anchor;
        }
        self.anchor = anchor;
        self.close(tree);
        let language = analysis.language_of(editor).unwrap_or_default().to_string();
        let popup = doc_popup::show_with(
            tree,
            DocPopup::signatures(&lines, Some((styler, &language))),
            None,
            anchor,
            Placement::Above,
        );
        self.open = Some((popup, editor, md));
        None
    }
}

/// The last `(` or `,` in `from..to` (chars), if that's text just typed
/// (a long stretch is a paste or a jump, not typing).
fn typed_trigger(rope: &oxide_syntax::Rope, from: usize, to: usize) -> Option<char> {
    if to - from > 200 || to > rope.len_chars() {
        return None;
    }
    rope.slice(from..to)
        .chars()
        .filter(|c| matches!(c, '(' | ','))
        .last()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trigger_anywhere_in_what_was_typed_counts() {
        let rope = oxide_syntax::Rope::from("names.insert(0, 5");
        let at = |s: &str| rope.to_string().find(s).unwrap();
        // `(0` typed in one frame.
        assert_eq!(typed_trigger(&rope, at("("), at(","),), Some('('));
        assert_eq!(
            typed_trigger(&rope, at("insert"), rope.len_chars()),
            Some(',')
        );
        assert_eq!(typed_trigger(&rope, at("5"), rope.len_chars()), None);
        assert_eq!(typed_trigger(&rope, 0, at("(")), None);
    }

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
