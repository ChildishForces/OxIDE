//! Select Imports to Add (D-606), IntelliJ's dialog for pasted code when
//! imports on paste are set to Ask: a checkbox for each import found, all
//! ticked; OK adds those ticked.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label, toggle};
use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::vstack;

/// At most this many imports listed.
pub const MAX: usize = 16;

#[derive(Clone)]
struct Form {
    prompt: &'static str,
    titles: Vec<String>,
    states: Rc<RefCell<Vec<State<bool>>>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.states, &o.states)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        // A fixed pool, called in the same order each time.
        let states: Vec<State<bool>> = (0..MAX).map(|_| cx.state(|| true)).collect();
        *self.states.borrow_mut() = states.clone();
        let rows: Vec<_> = self
            .titles
            .iter()
            .zip(&states)
            .map(|(t, s)| toggle(t.clone(), *s))
            .collect();
        vstack![
            label(self.prompt).size(12.0).secondary().wrap(),
            oxide_ui::kit::view::vstack(rows).spacing(6.0),
        ]
        .spacing(10.0)
        .padding(4.0)
        .frame(Some(460.0), None)
    }
}

/// An open Select Imports to Add dialog.
pub struct ImportDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    states: Rc<RefCell<Vec<State<bool>>>>,
    count: usize,
}

impl ImportDialog {
    /// Show it for the imports titled `titles`.
    pub fn show(tree: &mut WidgetTree, titles: Vec<String>) -> Self {
        Self::show_titled(
            tree,
            "Select Imports to Add",
            "Pasted code uses names not imported here. Add these imports?",
            titles,
        )
    }

    /// The same dialog for other offers about pasted code (S23: a
    /// profile's paste check), with its own title and question.
    pub fn show_titled(
        tree: &mut WidgetTree,
        title: &'static str,
        prompt: &'static str,
        titles: Vec<String>,
    ) -> Self {
        let states: Rc<RefCell<Vec<State<bool>>>> = Rc::default();
        let count = titles.len().min(MAX);
        let form = Form {
            prompt,
            titles: titles.into_iter().take(MAX).collect(),
            states: states.clone(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, form);
            })),
            &["OK", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            states,
            count,
        }
    }

    /// Each frame: once answered, the rows ticked (none if cancelled).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Vec<usize>> {
        let c = self.choice.take()?;
        tree.close_overlay(self.overlay);
        if c != 0 {
            return Some(Vec::new());
        }
        Some(self.ticked())
    }

    /// The rows ticked now.
    pub fn ticked(&self) -> Vec<usize> {
        let s = self.states.borrow();
        (0..self.count)
            .filter(|&i| s.get(i).is_some_and(|s| s.get()))
            .collect()
    }

    /// Untick row `i` (tests).
    #[cfg(test)]
    pub fn untick_for_tests(&self, i: usize) {
        self.states.borrow()[i].set(false);
    }

    /// Choose a button (tests).
    #[cfg(test)]
    pub fn choose_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }
}
