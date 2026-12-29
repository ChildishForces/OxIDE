//! The log's history dialogs (D-663), as IntelliJ's: a commit message to
//! edit (Edit Commit Message, Squash Commits), and Reset Current Branch
//! to Here's mode.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_git::rewrite::ResetMode;
use oxide_ui::kit::taffy::Dimension;
use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label, picker};
use oxide_ui::kit::widgets::{CardRow, Dialog, DialogContent, DialogHeader, Panel};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::{theme, vstack};

/// The message's editor, focused.
fn message(
    tree: &mut WidgetTree,
    parent: WidgetId,
    width: f32,
    text: &str,
    editor: &Cell<Option<WidgetId>>,
) {
    let size = (Dimension::length(width), Dimension::length(180.0));
    let frame = crate::vcs_cards::frame(size.0, size.1).background(theme::BG);
    let frame = tree.add_child(parent, frame);
    let view = EditorView::new(text, None, Box::new(|_| Vec::new())).plain("Commit Message");
    let id = tree.add_child(frame, view);
    tree.set_focus(Some(id));
    editor.set(Some(id));
}

/// A commit message to edit, in a dialog.
pub struct MessageDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    editor: Rc<Cell<Option<WidgetId>>>,
    /// OK without a message too.
    pub may_be_empty: bool,
}

impl MessageDialog {
    /// `title`, the message to start from, and the button that accepts.
    pub fn show(tree: &mut WidgetTree, title: &str, initial: &str, ok: &str) -> Self {
        let editor: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let e = editor.clone();
        let content =
            move |tree: &mut WidgetTree, body: WidgetId| message(tree, body, 520.0, initial, &e);
        let content = Some(Box::new(content) as DialogContent);
        let buttons = [ok, "Cancel"];
        let (overlay, choice) = Dialog::show_with(tree, title, &[], content, &buttons, 0, 1);
        Self {
            overlay,
            choice,
            editor,
            may_be_empty: false,
        }
    }

    /// [`show`](Self::show) for the message of commits, shown over it.
    pub(crate) fn show_about(
        tree: &mut WidgetTree,
        header: DialogHeader,
        commits: Vec<CardRow>,
        initial: &str,
        ok: &str,
    ) -> Self {
        let editor: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let e = editor.clone();
        let content = move |tree: &mut WidgetTree, body: WidgetId| {
            let all = tree.add_child(body, Panel::new(crate::mcp_pages::column(12.0)));
            if !commits.is_empty() {
                crate::vcs_cards::group(tree, all, commits);
            }
            message(tree, all, 560.0, initial, &e);
        };
        let buttons = [ok, "Cancel"];
        let (overlay, choice) =
            Dialog::show_headed(tree, header, Box::new(content), &buttons, 0, 1);
        Self {
            overlay,
            choice,
            editor,
            may_be_empty: false,
        }
    }

    fn text(&self, tree: &mut WidgetTree) -> String {
        self.editor
            .get()
            .and_then(|e| tree.get_mut_quiet::<EditorView>(e))
            .map(|e| e.buffer.text())
            .unwrap_or_default()
    }

    /// Each frame: the message once accepted (`Some(None)`: cancelled). OK
    /// only while there's a message.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<String>> {
        let empty = !self.may_be_empty && self.text(tree).trim().is_empty();
        Dialog::set_default_enabled(tree, self.overlay, !empty);
        let c = self.choice.take()?;
        if c == 0 && empty {
            return None;
        }
        // Read before closing: the editor goes with the dialog.
        let text = self.text(tree).trim_end().to_string();
        tree.close_overlay(self.overlay);
        Some((c == 0).then_some(text))
    }

    #[cfg(test)]
    pub fn text_for_tests(&self, tree: &mut WidgetTree) -> String {
        self.text(tree)
    }

    /// `text` typed and the button pressed (tests).
    #[cfg(test)]
    pub fn answer_for_tests(&self, tree: &mut WidgetTree, text: &str) {
        if let Some(e) = self
            .editor
            .get()
            .and_then(|e| tree.get_mut_quiet::<EditorView>(e))
        {
            let all = 0..e.buffer.len_chars();
            e.buffer.apply_edits(vec![(all, text.to_string())], 0);
        }
        self.choice.set(Some(0));
    }
}

#[derive(Clone)]
struct ResetForm {
    mode: Rc<RefCell<Option<State<String>>>>,
}

impl PartialEq for ResetForm {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.mode, &o.mode)
    }
}

fn explain(mode: &str) -> &'static str {
    match mode {
        "soft" => "Files won't change; the commits' changes stay, staged.",
        "hard" => "Files go back to that commit; changes since it, and local ones, are lost.",
        "keep" => "Files go back to that commit; local changes are kept (refused if they'd clash).",
        _ => "Files won't change; the commits' changes stay, not staged.",
    }
}

impl Component for ResetForm {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let mode = cx.state(|| "mixed".to_string());
        *self.mode.borrow_mut() = Some(mode);
        let options = [
            ("soft", "Soft"),
            ("mixed", "Mixed"),
            ("hard", "Hard"),
            ("keep", "Keep"),
        ]
        .iter()
        .map(|(v, t)| (v.to_string(), t.to_string()))
        .collect();
        vstack![
            label("Reset mode:").size(12.0).secondary(),
            picker(options, mode),
            label(explain(&mode.get())).size(12.0).secondary(),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(440.0), None)
    }
}

/// Reset Current Branch to Here: which mode.
pub struct ResetDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    mode: Rc<RefCell<Option<State<String>>>>,
}

impl ResetDialog {
    /// For the current branch `branch` to `short` (a commit's short hash).
    pub fn show(tree: &mut WidgetTree, branch: &str, short: &str) -> Self {
        let mode: Rc<RefCell<Option<State<String>>>> = Rc::default();
        let form = ResetForm { mode: mode.clone() };
        let title = format!("Reset {branch} to {short}");
        let (overlay, choice) = Dialog::show_with(
            tree,
            &title,
            &["The reflog keeps the commits: git reflog finds them again."],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, form);
            })),
            &["Reset", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            mode,
        }
    }

    /// Each frame: the mode once chosen (`Some(None)`: cancelled).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<ResetMode>> {
        let c = self.choice.take()?;
        tree.close_overlay(self.overlay);
        if c != 0 {
            return Some(None);
        }
        let m = self.mode.borrow().map(|m| m.get()).unwrap_or_default();
        Some(Some(match m.as_str() {
            "soft" => ResetMode::Soft,
            "hard" => ResetMode::Hard,
            "keep" => ResetMode::Keep,
            _ => ResetMode::Mixed,
        }))
    }

    /// `mode` chosen and Reset pressed (tests).
    #[cfg(test)]
    pub fn answer_for_tests(&self, mode: &str) {
        if let Some(m) = *self.mode.borrow() {
            m.set(mode.to_string());
        }
        self.choice.set(Some(0));
    }
}

#[derive(Clone)]
struct TextForm {
    prompt: String,
    initial: String,
    toggle: Option<(String, bool)>,
    /// A password (D-819): typed as `*`s.
    secure: bool,
    text: Rc<RefCell<Option<State<String>>>>,
    on: Rc<RefCell<Option<State<bool>>>>,
}

impl PartialEq for TextForm {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.text, &o.text)
    }
}

impl Component for TextForm {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let text = cx.state(|| self.initial.clone());
        let on = cx.state(|| self.toggle.as_ref().is_some_and(|t| t.1));
        *self.text.borrow_mut() = Some(text);
        *self.on.borrow_mut() = Some(on);
        vstack![
            label(self.prompt.clone()).size(12.0).secondary().wrap(),
            if self.secure {
                oxide_ui::kit::view::text_field("", text)
                    .width(392.0)
                    .secure()
            } else {
                oxide_ui::kit::view::text_field("", text).width(392.0)
            },
            self.toggle
                .as_ref()
                .map(|(t, _)| oxide_ui::kit::view::toggle(t.clone(), on)),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(400.0), None)
    }
}

/// A name asked for (D-669: a changelist's), with an option to tick.
pub struct TextDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    form: TextForm,
    /// The button that cancels (the last).
    cancel: usize,
}

impl TextDialog {
    /// `title`, the field's `prompt` and starting text, an option (its
    /// title and whether it starts ticked), and the button that accepts.
    pub fn show(
        tree: &mut WidgetTree,
        title: &str,
        prompt: &str,
        initial: &str,
        toggle: Option<(&str, bool)>,
        ok: &str,
    ) -> Self {
        Self::show_with(tree, title, prompt, initial, toggle, ok, false)
    }

    /// A password asked for (D-819: `$Password$`): typed as `*`s.
    pub fn show_secure(tree: &mut WidgetTree, title: &str, prompt: &str) -> Self {
        Self::show_with(tree, title, prompt, "", None, "OK", true)
    }

    fn show_with(
        tree: &mut WidgetTree,
        title: &str,
        prompt: &str,
        initial: &str,
        toggle: Option<(&str, bool)>,
        ok: &str,
        secure: bool,
    ) -> Self {
        Self::show_buttons_with(
            tree,
            title,
            prompt,
            initial,
            toggle,
            &[ok, "Cancel"],
            secure,
        )
    }

    /// With buttons of its own (S23: Rename's Refactor, Preview, Cancel),
    /// the first the default and the last cancelling; answered by
    /// [`sync_choice`](Self::sync_choice).
    pub fn show_buttons(
        tree: &mut WidgetTree,
        title: &str,
        prompt: &str,
        initial: &str,
        buttons: &[&str],
    ) -> Self {
        Self::show_buttons_with(tree, title, prompt, initial, None, buttons, false)
    }

    fn show_buttons_with(
        tree: &mut WidgetTree,
        title: &str,
        prompt: &str,
        initial: &str,
        toggle: Option<(&str, bool)>,
        buttons: &[&str],
        secure: bool,
    ) -> Self {
        let cancel = buttons.len().saturating_sub(1);
        let form = TextForm {
            prompt: prompt.to_string(),
            initial: initial.to_string(),
            secure,
            toggle: toggle.map(|(t, on)| (t.to_string(), on)),
            text: Rc::default(),
            on: Rc::default(),
        };
        let f = form.clone();
        let (overlay, choice) = Dialog::show_with(
            tree,
            title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, f);
            })),
            buttons,
            0,
            cancel,
        );
        Self {
            overlay,
            choice,
            form,
            cancel,
        }
    }

    fn text(&self) -> String {
        self.form.text.borrow().map(|t| t.get()).unwrap_or_default()
    }

    /// The button pressed (not the cancelling one) and the text, once
    /// answered (`Some(None)`: cancelled); only with some text.
    pub fn sync_choice(&mut self, tree: &mut WidgetTree) -> Option<Option<(usize, String)>> {
        let empty = self.text().trim().is_empty();
        Dialog::set_default_enabled(tree, self.overlay, !empty);
        let c = self.choice.take()?;
        if c != self.cancel && empty {
            return None;
        }
        tree.close_overlay(self.overlay);
        Some((c != self.cancel).then(|| (c, self.text().trim().to_string())))
    }

    /// The text and the option once accepted (`Some(None)`: cancelled); OK
    /// only with some text.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<(String, bool)>> {
        let empty = self.text().trim().is_empty();
        Dialog::set_default_enabled(tree, self.overlay, !empty);
        let c = self.choice.take()?;
        if c != self.cancel && empty {
            return None;
        }
        tree.close_overlay(self.overlay);
        let on = self.form.on.borrow().is_some_and(|o| o.get());
        Some((c != self.cancel).then(|| (self.text().trim().to_string(), on)))
    }

    /// `text` typed and OK pressed (tests).
    #[cfg(test)]
    pub fn answer_for_tests(&self, text: &str) {
        if let Some(t) = *self.form.text.borrow() {
            t.set(text.to_string());
        }
        self.choice.set(Some(0));
    }
}
