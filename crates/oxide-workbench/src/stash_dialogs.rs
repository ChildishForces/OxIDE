//! Stash Changes and Unstash Changes (D-666), IntelliJ's dialogs: a
//! message and Keep index to stash; to unstash, the stashes, the selected
//! one's files (double-click one for its diff), Pop stash, Reinstate
//! index, As new branch, and Apply, Drop and Clear.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_git::stash::Stash;
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label, text_field, toggle};
use oxide_ui::kit::widgets::{Dialog, ListView, Panel};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::vstack;

#[derive(Clone, Default)]
struct StashForm {
    branch: String,
    message: Rc<RefCell<Option<State<String>>>>,
    keep: Rc<RefCell<Option<State<bool>>>>,
}

impl PartialEq for StashForm {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.message, &o.message)
    }
}

impl Component for StashForm {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let message = cx.state(String::new);
        let keep = cx.state(|| false);
        *self.message.borrow_mut() = Some(message);
        *self.keep.borrow_mut() = Some(keep);
        vstack![
            label(format!("Current branch: {}", self.branch))
                .size(12.0)
                .secondary()
                .wrap(),
            label("Message:").size(12.0).secondary(),
            text_field("", message).width(392.0),
            toggle("Keep index", keep),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(400.0), None)
    }
}

/// Stash Changes: what was asked.
pub struct StashDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    form: StashForm,
}

impl StashDialog {
    pub fn show(tree: &mut WidgetTree, branch: &str) -> Self {
        let form = StashForm {
            branch: branch.to_string(),
            ..Default::default()
        };
        let f = form.clone();
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Stash",
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, f);
            })),
            &["Create Stash", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            form,
        }
    }

    /// The message and Keep index once asked (`Some(None)`: cancelled).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<(String, bool)>> {
        let c = self.choice.take()?;
        tree.close_overlay(self.overlay);
        if c != 0 {
            return Some(None);
        }
        let m = self
            .form
            .message
            .borrow()
            .map(|m| m.get())
            .unwrap_or_default();
        let k = self.form.keep.borrow().is_some_and(|k| k.get());
        Some(Some((m, k)))
    }

    /// `message` typed and Create Stash pressed (tests).
    #[cfg(test)]
    pub fn answer_for_tests(&self, message: &str, keep: bool) {
        if let Some(m) = *self.form.message.borrow() {
            m.set(message.to_string());
        }
        if let Some(k) = *self.form.keep.borrow() {
            k.set(keep);
        }
        self.choice.set(Some(0));
    }
}

/// Stashes, or shelves (D-668): the same dialog, its words and options
/// each's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SavedKind {
    #[default]
    Stash,
    Shelf,
}

#[derive(Clone, Default)]
struct UnstashForm {
    kind: SavedKind,
    pop: Rc<RefCell<Option<State<bool>>>>,
    index: Rc<RefCell<Option<State<bool>>>>,
    branch: Rc<RefCell<Option<State<String>>>>,
}

impl PartialEq for UnstashForm {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.pop, &o.pop)
    }
}

impl Component for UnstashForm {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let shelf = self.kind == SavedKind::Shelf;
        let pop = cx.state(|| shelf);
        let index = cx.state(|| false);
        let branch = cx.state(String::new);
        *self.pop.borrow_mut() = Some(pop);
        *self.index.borrow_mut() = Some(index);
        *self.branch.borrow_mut() = Some(branch);
        vstack![
            toggle(
                if shelf {
                    "Remove successfully applied files from the shelf"
                } else {
                    "Pop stash"
                },
                pop
            ),
            (!shelf).then(|| toggle("Reinstate index", index)),
            (!shelf).then(|| label("As new branch:").size(12.0).secondary()),
            (!shelf).then(|| text_field("", branch).width(392.0)),
        ]
        .spacing(8.0)
        .padding(4.0)
        .frame(Some(560.0), None)
    }
}

/// What the Unstash dialog asks the workbench for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UnstashAsk {
    /// The selected stash's files.
    Files(String),
    /// A file's change in the stash: the stash's commit, the file, and
    /// whether it was untracked.
    View(String, PathBuf, bool),
    Apply {
        name: String,
        pop: bool,
        index: bool,
        branch: Option<String>,
    },
    Drop(String),
    Clear,
    Close,
}

#[derive(Default)]
struct Shared {
    stashes: Vec<Stash>,
    selected: usize,
    files: Vec<(char, PathBuf)>,
    root: PathBuf,
    asks: Vec<UnstashAsk>,
}

/// A question open over the dialog: its overlay, the answer, the ask.
type Confirm = (WidgetId, Rc<Cell<Option<usize>>>, UnstashAsk);

/// Unstash Changes, open.
pub struct UnstashDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    shared: Rc<RefCell<Shared>>,
    lists: Rc<Cell<Option<(WidgetId, WidgetId)>>>,
    form: UnstashForm,
    kind: SavedKind,
    /// Drop or Clear asked about: its question and what it does.
    confirm: Option<Confirm>,
}

impl UnstashDialog {
    /// For `kind`: stashes (Unstash Changes) or shelves (Unshelve), each
    /// as a `Stash` (a shelf's name and id: its folder).
    pub fn show(
        tree: &mut WidgetTree,
        root: PathBuf,
        stashes: Vec<Stash>,
        kind: SavedKind,
    ) -> Self {
        let first = stashes.first().map(|s| s.name.clone());
        let shared = Rc::new(RefCell::new(Shared {
            stashes,
            root,
            ..Default::default()
        }));
        let form = UnstashForm {
            kind,
            ..Default::default()
        };
        let shelf = kind == SavedKind::Shelf;
        let lists: Rc<Cell<Option<(WidgetId, WidgetId)>>> = Rc::default();
        let (sh, f, l) = (shared.clone(), form.clone(), lists.clone());
        let (title, buttons): (&str, &[&str]) = if shelf {
            ("Unshelve Changes", &["Unshelve", "Delete", "Cancel"])
        } else {
            (
                "Unstash Changes",
                &["Apply Stash", "Drop", "Clear", "Cancel"],
            )
        };
        let cancel = buttons.len() - 1;
        let (overlay, choice) = Dialog::show_with(
            tree,
            title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let frame = |tree: &mut WidgetTree, h: f32| {
                    tree.add_child(
                        body,
                        Panel::new(Style {
                            size: oxide_ui::kit::taffy::Size {
                                width: Dimension::length(560.0),
                                height: Dimension::length(h),
                            },
                            ..Default::default()
                        })
                        .focus_frame(),
                    )
                };
                let heading = |tree: &mut WidgetTree, t: &str| {
                    tree.add_child(
                        body,
                        oxide_ui::kit::widgets::Label::new(t)
                            .color(oxide_ui::theme::UI_TEXT_SECONDARY),
                    );
                };
                heading(tree, if shelf { "Shelves" } else { "Stashes" });
                let top = frame(tree, 150.0);
                let (s1, s2) = (sh.clone(), sh.clone());
                let n = sh.borrow().stashes.len();
                let stashes = tree.add_child(
                    top,
                    ListView::new(n, move |i| {
                        s1.borrow()
                            .stashes
                            .get(i)
                            .map(|s| format!("{}   {}", s.name, s.message))
                            .unwrap_or_default()
                    })
                    .labeled(if shelf { "Shelves" } else { "Stashes" })
                    .on_select(move |_, i| {
                        let mut s = s2.borrow_mut();
                        s.selected = i;
                        if let Some(name) = s.stashes.get(i).map(|s| s.name.clone()) {
                            s.files.clear();
                            s.asks.push(UnstashAsk::Files(name));
                        }
                    }),
                );
                if let Some(l) = tree.get_mut::<ListView>(stashes) {
                    l.selected = (n > 0).then_some(0);
                }
                heading(
                    tree,
                    if shelf {
                        "Changes on the shelf (double-click one for its diff)"
                    } else {
                        "Changes in the stash (double-click one for its diff)"
                    },
                );
                let bottom = frame(tree, 130.0);
                let (s3, s4) = (sh.clone(), sh.clone());
                let files = tree.add_child(
                    bottom,
                    ListView::new(0, move |i| {
                        let s = s3.borrow();
                        s.files
                            .get(i)
                            .map(|(k, p)| {
                                let rel = p.strip_prefix(&s.root).unwrap_or(p);
                                format!("{k}   {}", rel.display())
                            })
                            .unwrap_or_default()
                    })
                    .labeled("Files")
                    .on_activate(move |_, i| {
                        let mut s = s4.borrow_mut();
                        let id = s.stashes.get(s.selected).map(|x| x.id.clone());
                        if let (Some(id), Some((k, p))) = (id, s.files.get(i).cloned()) {
                            s.asks.push(UnstashAsk::View(id, p, k == '?'));
                        }
                    }),
                );
                oxide_ui::kit::view::hosting(tree, body, f);
                tree.set_focus(Some(stashes));
                l.set(Some((stashes, files)));
            })),
            buttons,
            0,
            cancel,
        );
        if let Some(name) = first {
            shared.borrow_mut().asks.push(UnstashAsk::Files(name));
        }
        Self {
            overlay,
            choice,
            shared,
            lists,
            form,
            kind,
            confirm: None,
        }
    }

    /// The stashes again (after Drop): the selection kept in range.
    pub fn set_stashes(&mut self, tree: &mut WidgetTree, stashes: Vec<Stash>) {
        let name = {
            let mut s = self.shared.borrow_mut();
            s.stashes = stashes;
            s.selected = s.selected.min(s.stashes.len().saturating_sub(1));
            s.files.clear();
            s.stashes.get(s.selected).map(|x| x.name.clone())
        };
        if let Some((list, files)) = self.lists.get() {
            let n = self.shared.borrow().stashes.len();
            let sel = self.shared.borrow().selected;
            if let Some(l) = tree.get_mut::<ListView>(list) {
                l.set_rows(n);
                l.selected = (n > 0).then_some(sel);
                l.refresh();
            }
            if let Some(l) = tree.get_mut::<ListView>(files) {
                l.set_rows(0);
            }
        }
        if let Some(n) = name {
            self.shared.borrow_mut().asks.push(UnstashAsk::Files(n));
        }
    }

    /// `name`'s files, if it's still the one selected.
    pub fn set_files(&mut self, tree: &mut WidgetTree, name: &str, files: Vec<(char, PathBuf)>) {
        {
            let mut s = self.shared.borrow_mut();
            if s.stashes.get(s.selected).is_none_or(|x| x.name != name) {
                return;
            }
            s.files = files;
        }
        if let Some((_, l)) = self.lists.get() {
            let n = self.shared.borrow().files.len();
            if let Some(v) = tree.get_mut::<ListView>(l) {
                v.set_rows(n);
                v.refresh();
            }
        }
    }

    fn selected(&self) -> Option<String> {
        let s = self.shared.borrow();
        s.stashes.get(s.selected).map(|x| x.name.clone())
    }

    /// Each frame: what's asked of the workbench.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Vec<UnstashAsk> {
        let mut out: Vec<UnstashAsk> = std::mem::take(&mut self.shared.borrow_mut().asks);
        if let Some((o, c, _)) = &self.confirm {
            if let Some(answer) = c.take() {
                tree.close_overlay(*o);
                if let Some((_, _, ask)) = self.confirm.take()
                    && answer == 0
                {
                    out.push(ask);
                }
            }
            return out;
        }
        let Some(c) = self.choice.take() else {
            return out;
        };
        match c {
            0 => {
                let Some(name) = self.selected() else {
                    return out;
                };
                let get =
                    |s: &Rc<RefCell<Option<State<bool>>>>| s.borrow().is_some_and(|v| v.get());
                let branch = self
                    .form
                    .branch
                    .borrow()
                    .map(|b| b.get().trim().to_string())
                    .filter(|b| !b.is_empty());
                tree.close_overlay(self.overlay);
                out.push(UnstashAsk::Apply {
                    name,
                    pop: get(&self.form.pop),
                    index: get(&self.form.index),
                    branch,
                });
                out.push(UnstashAsk::Close);
            }
            1 | 2 if !(c == 2 && self.kind == SavedKind::Shelf) => {
                let ask = if c == 1 {
                    match self.selected() {
                        Some(n) => UnstashAsk::Drop(n),
                        None => return out,
                    }
                } else {
                    UnstashAsk::Clear
                };
                let (title, msg) = match &ask {
                    UnstashAsk::Drop(_) if self.kind == SavedKind::Shelf => (
                        "Delete Shelf",
                        "Delete the selected shelf? Its changes are lost.".to_string(),
                    ),
                    UnstashAsk::Drop(n) => {
                        ("Drop Stash", format!("Drop {n}? Its changes are lost."))
                    }
                    _ => (
                        "Clear Stashes",
                        "Drop every stash? Their changes are lost.".to_string(),
                    ),
                };
                let ok = if self.kind == SavedKind::Shelf {
                    "Delete"
                } else {
                    "Drop"
                };
                let (o, ch) = Dialog::show(tree, title, &[&msg], &[ok, "Cancel"], 0, 1);
                self.confirm = Some((o, ch, ask));
            }
            _ => {
                tree.close_overlay(self.overlay);
                out.push(UnstashAsk::Close);
            }
        }
        out
    }

    /// Press a button (tests): 0 Apply, 1 Drop, 2 Clear, 3 Cancel; and
    /// answer a question.
    #[cfg(test)]
    pub fn press_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }

    #[cfg(test)]
    pub fn confirm_for_tests(&self) {
        if let Some((_, c, _)) = &self.confirm {
            c.set(Some(0));
        }
    }

    #[cfg(test)]
    pub fn set_pop_for_tests(&self, pop: bool) {
        if let Some(p) = *self.form.pop.borrow() {
            p.set(pop);
        }
    }

    #[cfg(test)]
    pub fn ask_for_tests(&self, ask: UnstashAsk) {
        self.shared.borrow_mut().asks.push(ask);
    }

    #[cfg(test)]
    pub fn files_for_tests(&self) -> Vec<(char, PathBuf)> {
        self.shared.borrow().files.clone()
    }

    #[cfg(test)]
    pub fn stash_count_for_tests(&self) -> usize {
        self.shared.borrow().stashes.len()
    }
}
