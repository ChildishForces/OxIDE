//! Move's dialog (F6, D-609), IntelliJ's: the file's items, each with a
//! checkbox (those at the caret or in the selection ticked), where to (a
//! file of the workspace, or a new one named here), and Refactor, Preview
//! (the lines that would change, listed here) or Cancel.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::kit::view::{
    Component, State, View, ViewCx, ViewExt, label, picker, text_field, toggle,
};
use oxide_ui::kit::widgets::Dialog;
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::{hstack, vstack};

/// At most this many items listed.
pub const MAX_ITEMS: usize = 40;

/// The picker's value for a new file.
const NEW: &str = "\u{1}new";

/// Where to.
#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    File(PathBuf),
    /// A new module, by name.
    New(String),
}

/// What the dialog was left with.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub names: Vec<String>,
    pub target: Target,
}

/// A button pressed.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Refactor(Answer),
    /// The lines that would change, the dialog staying open.
    Preview(Answer),
    Cancel,
}

#[derive(Default)]
struct Handles {
    ticks: Vec<State<bool>>,
    target: Option<State<String>>,
    new_name: Option<State<String>>,
    preview: Option<State<Vec<String>>>,
}

#[derive(Clone)]
struct Form {
    title: String,
    items: Vec<String>,
    checked: Vec<String>,
    /// (path, label).
    targets: Vec<(String, String)>,
    handles: Rc<RefCell<Handles>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.handles, &o.handles)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        // A fixed pool, called in the same order each time.
        let ticks: Vec<State<bool>> = (0..MAX_ITEMS)
            .map(|i| cx.state(|| self.items.get(i).is_some_and(|n| self.checked.contains(n))))
            .collect();
        let first = self
            .targets
            .first()
            .map_or_else(String::new, |t| t.0.clone());
        let target = cx.state(|| first);
        let new_name = cx.state(String::new);
        let preview = cx.state(Vec::<String>::new);
        {
            let mut h = self.handles.borrow_mut();
            h.ticks = ticks.clone();
            h.target = Some(target);
            h.new_name = Some(new_name);
            h.preview = Some(preview);
        }
        let mut options = self.targets.clone();
        options.push((NEW.to_string(), "New file…".to_string()));
        let rows: Vec<_> = self
            .items
            .iter()
            .zip(&ticks)
            .map(|(n, t)| toggle(n.clone(), *t))
            .collect();
        let new = target.get() == NEW;
        vstack![
            label(self.title.clone()).size(12.0).secondary(),
            label("Items").size(12.0).secondary(),
            oxide_ui::kit::view::vstack(rows).spacing(4.0),
            hstack![label("To"), picker(options, target).width(420.0)].spacing(8.0),
            new.then(|| {
                hstack![
                    label("Module name"),
                    text_field("name", new_name).frame(Some(240.0), None)
                ]
                .spacing(8.0)
            }),
            (!preview.get().is_empty()).then(|| {
                vstack![
                    label("Preview").size(12.0).secondary(),
                    oxide_ui::kit::view::vstack(
                        preview
                            .get()
                            .into_iter()
                            .map(|l| label(l).size(12.0))
                            .collect::<Vec<_>>()
                    )
                    .spacing(2.0),
                ]
                .spacing(4.0)
            }),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(620.0), None)
    }
}

/// An open Move dialog.
pub struct MoveDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    handles: Rc<RefCell<Handles>>,
    items: Vec<String>,
}

impl MoveDialog {
    /// Show it for `file`'s `items` (those `checked` ticked), the
    /// `targets` (path, label) to choose from.
    pub fn show(
        tree: &mut WidgetTree,
        file: &str,
        items: Vec<String>,
        checked: Vec<String>,
        targets: Vec<(PathBuf, String)>,
    ) -> Self {
        let handles: Rc<RefCell<Handles>> = Rc::default();
        let items: Vec<String> = items.into_iter().take(MAX_ITEMS).collect();
        let form = Form {
            title: format!("Move items of {file}"),
            items: items.clone(),
            checked,
            targets: targets
                .into_iter()
                .map(|(p, l)| (p.display().to_string(), l))
                .collect(),
            handles: handles.clone(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Move",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, form);
            })),
            &["Refactor", "Preview", "Cancel"],
            0,
            2,
        );
        Self {
            overlay,
            choice,
            handles,
            items,
        }
    }

    /// Each frame: a button pressed, if one was. Refactor and Cancel close
    /// it; Preview leaves it open.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Choice> {
        let c = self.choice.take()?;
        if c == 1 {
            return Some(Choice::Preview(self.answer()));
        }
        tree.close_overlay(self.overlay);
        Some(if c == 0 {
            Choice::Refactor(self.answer())
        } else {
            Choice::Cancel
        })
    }

    /// The items ticked and the target as they stand.
    pub fn answer(&self) -> Answer {
        let h = self.handles.borrow();
        let names = self
            .items
            .iter()
            .zip(&h.ticks)
            .filter(|(_, t)| t.get())
            .map(|(n, _)| n.clone())
            .collect();
        let value = h.target.map(|t| t.get()).unwrap_or_default();
        let target = if value == NEW {
            Target::New(
                h.new_name
                    .map(|n| n.get())
                    .unwrap_or_default()
                    .trim()
                    .to_string(),
            )
        } else {
            Target::File(PathBuf::from(value))
        };
        Answer { names, target }
    }

    /// Show the preview's lines.
    pub fn set_preview(&self, lines: Vec<String>) {
        if let Some(p) = self.handles.borrow().preview {
            p.set(lines);
        }
    }

    /// The preview shown (tests).
    #[cfg(test)]
    pub fn preview_for_tests(&self) -> Vec<String> {
        self.handles
            .borrow()
            .preview
            .map(|p| p.get())
            .unwrap_or_default()
    }

    /// Tick or untick item `i` (tests).
    #[cfg(test)]
    pub fn tick_for_tests(&self, i: usize, on: bool) {
        self.handles.borrow().ticks[i].set(on);
    }

    /// Choose a new file named `name` (tests).
    #[cfg(test)]
    pub fn new_file_for_tests(&self, name: &str) {
        let h = self.handles.borrow();
        if let (Some(t), Some(n)) = (h.target, h.new_name) {
            t.set(NEW.into());
            n.set(name.into());
        }
    }

    /// Press a button (tests).
    #[cfg(test)]
    pub fn choose_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer: the items ticked, and a file or a new module named.
    #[test]
    fn answers_follow_ticks_and_target() {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        let d = MoveDialog::show(
            &mut tree,
            "a.rs",
            vec!["A".into(), "B".into(), "C".into()],
            vec!["B".into()],
            vec![(PathBuf::from("/p/b.rs"), "b.rs".into())],
        );
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        oxide_ui::kit::view::flush(&mut tree);
        assert_eq!(
            d.answer(),
            Answer {
                names: vec!["B".into()],
                target: Target::File("/p/b.rs".into()),
            }
        );
        d.tick_for_tests(2, true);
        d.new_file_for_tests("inputs");
        assert_eq!(
            d.answer(),
            Answer {
                names: vec!["B".into(), "C".into()],
                target: Target::New("inputs".into()),
            }
        );
    }
}
