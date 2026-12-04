//! Rename (⇧F6, D-097), IntelliJ's in-place rename: the name becomes
//! editable where it stands (an `InlineEdit` laid exactly over it, the
//! editor's font), selected so typing replaces it. Enter renames it
//! everywhere the language server finds it; Escape or a click elsewhere
//! cancels. The buffer isn't touched until then, so the whole rename is
//! one undo step per file (`workspace_edit`).

use std::cell::RefCell;
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_render::Rect;
use oxide_ui::kit::widgets::InlineEdit;
use oxide_ui::kit::{OverlayOptions, Placement, WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::analysis::RenameTarget;

/// How the in-place editor ended: `Some(name)` on Enter, `None` on
/// Escape; nothing yet while it's open.
type Outcome = Rc<RefCell<Option<Option<String>>>>;

#[derive(Default)]
pub struct Rename {
    /// The in-place editor, what it renames, and how it ended.
    open: Option<(WidgetId, RenameTarget, Outcome)>,
}

/// The InlineEdit's text inset (it draws text 2 px in).
const INSET: f32 = 2.0;

impl Rename {
    /// Make `target`'s name editable in place.
    pub fn start(&mut self, tree: &mut WidgetTree, target: RenameTarget) {
        self.cancel(tree);
        let Some(e) = tree.get_mut_quiet::<EditorView>(target.editor) else {
            return;
        };
        let start = e.char_rect(target.range.start);
        let end = e.char_rect(target.range.end);
        let (size, line) = (e.font_size(), e.line_height());
        let anchor = Rect::new(start.x - INSET, start.y, 1.0, line);
        // Cover the old name even if the new one is shorter.
        let min_w = (end.x - start.x) + 2.0 * INSET + 2.0;
        let outcome: Outcome = Rc::default();
        let o = outcome.clone();
        let edit = InlineEdit::new(&target.name, theme::MONO_FONT, size, line)
            .min_width(min_w)
            .on_done(move |_, name| *o.borrow_mut() = Some(name.map(str::to_string)));
        let overlay = tree.show_overlay(
            edit,
            anchor,
            OverlayOptions {
                placement: Placement::At,
                gap: 0.0,
                takes_keys_first: true,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        tree.set_focus(Some(overlay));
        self.open = Some((overlay, target, outcome));
    }

    /// The new name, once Enter was pressed (and it's a change): the
    /// target and the name. Focus goes back to the editor however it ended.
    pub fn finished(&mut self, tree: &mut WidgetTree) -> Option<(RenameTarget, String)> {
        let (overlay, _, outcome) = self.open.as_ref()?;
        let ended = outcome.borrow_mut().take();
        let closed = !tree.is_overlay(*overlay);
        if ended.is_none() && !closed {
            return None; // still editing
        }
        let (overlay, target, _) = self.open.take()?;
        tree.close_overlay(overlay);
        tree.set_focus(Some(target.editor));
        let name = ended.flatten()?;
        let name = name.trim().to_string();
        (!name.is_empty() && name != target.name).then_some((target, name))
    }

    /// The in-place editor closed for the Rename dialog (⇧F6 again, S23):
    /// what it renames, and the name typed so far.
    pub fn take_for_dialog(&mut self, tree: &mut WidgetTree) -> Option<(RenameTarget, String)> {
        let (overlay, target, _) = self.open.take()?;
        let typed = tree
            .get_mut_quiet::<InlineEdit>(overlay)
            .map_or_else(|| target.name.clone(), |e| e.text().to_string());
        tree.close_overlay(overlay);
        Some((target, typed))
    }

    pub fn cancel(&mut self, tree: &mut WidgetTree) {
        if let Some((overlay, target, _)) = self.open.take() {
            tree.close_overlay(overlay);
            tree.set_focus(Some(target.editor));
        }
    }
}
