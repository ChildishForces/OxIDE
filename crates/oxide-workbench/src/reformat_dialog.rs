//! Reformat File… (⌥⇧⌘L, D-593), IntelliJ's dialog: reformat the file
//! (or only the selected text), optimizing its imports too if asked; the
//! choices are remembered for next time.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label, toggle};
use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::vstack;

/// What the dialog asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    /// Only the selected text (offered when there is one).
    pub selection: bool,
    pub optimize_imports: bool,
}

#[derive(Default)]
struct Handles {
    selection: Option<State<bool>>,
    imports: Option<State<bool>>,
}

#[derive(Clone)]
struct Form {
    file: String,
    has_selection: bool,
    initial: Choice,
    handles: Rc<RefCell<Handles>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        self.file == o.file && Rc::ptr_eq(&self.handles, &o.handles)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let selection = cx.state(|| self.initial.selection && self.has_selection);
        let imports = cx.state(|| self.initial.optimize_imports);
        {
            let mut h = self.handles.borrow_mut();
            h.selection = Some(selection);
            h.imports = Some(imports);
        }
        vstack![
            label(format!("Reformat {}", self.file))
                .size(12.0)
                .secondary(),
            self.has_selection
                .then(|| toggle("Only the selected text", selection)),
            toggle("Optimize imports", imports),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(360.0), None)
    }
}

/// An open Reformat File dialog.
pub struct ReformatDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    handles: Rc<RefCell<Handles>>,
    /// The editor it reformats.
    pub editor: WidgetId,
}

impl ReformatDialog {
    /// Show it for `editor`'s `file`, with last time's `initial` choices.
    pub fn show(
        tree: &mut WidgetTree,
        editor: WidgetId,
        file: &str,
        has_selection: bool,
        initial: Choice,
    ) -> Self {
        let handles: Rc<RefCell<Handles>> = Rc::default();
        let form = Form {
            file: file.to_string(),
            has_selection,
            initial,
            handles: handles.clone(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Reformat File",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, form);
            })),
            &["Run", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            handles,
            editor,
        }
    }

    /// Each frame: the answer once given (`Some(None)`: cancelled).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<Choice>> {
        let c = self.choice.take()?;
        tree.close_overlay(self.overlay);
        if c != 0 {
            return Some(None);
        }
        Some(Some(self.answer()))
    }

    /// The choices as they stand.
    pub fn answer(&self) -> Choice {
        let h = self.handles.borrow();
        let get = |s: Option<State<bool>>| s.is_some_and(|s| s.get());
        Choice {
            selection: get(h.selection),
            optimize_imports: get(h.imports),
        }
    }

    /// Run as if chosen (tests).
    pub fn choose_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }
}
