//! Local History of a folder, the project or several files (D-815),
//! IntelliJ's: the changes made to the files in it, newest first (a
//! save, a deletion, a revert; labels among them), and the files the
//! selected change touched (`M`odified, `D`eleted, `A`dded). A file's
//! diff shows what the change did to it; **Revert** goes back to before
//! the selected change (it and every later one undone: IntelliJ's
//! "Revert Selected and Later Changes"), **Revert Selection** does it
//! for the selected files only, which is how a deleted file comes back.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_ui::kit::taffy::{
    AlignItems, Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Size, Style,
};
use oxide_ui::kit::widgets::{Button, Dialog, Label, ListView, Panel};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;

use crate::history::{Change, Entry, History};

const W: f32 = 860.0;
/// The lists' and the buttons' ids, once built.
type Ids = (Option<WidgetId>, Option<WidgetId>, Vec<WidgetId>);
const H: f32 = 440.0;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Req {
    Change(usize),
    File(usize),
    Diff,
    Revert,
    RevertSelection,
    /// Create Patch… for the selected change (S19).
    Patch,
    /// The search field's text (S19): changes whose files' text has it.
    Search(String),
}

/// What the window asks of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    /// A file's diff in a change: its text before and after (`None`: it
    /// didn't exist), and the sides' titles.
    Diff {
        path: PathBuf,
        before: Option<String>,
        after: Option<String>,
        titles: (String, String),
    },
    /// Revert to before a change (or to a label): the change, the scope,
    /// just these files (Revert Selection), and what to call it. The plan
    /// is made by the workbench after it saves what's open (D-847), so
    /// unsaved edits are in it, as IntelliJ's.
    Revert {
        change: Change,
        scope: Vec<PathBuf>,
        only: Option<Vec<PathBuf>>,
        what: String,
    },
    /// Create Patch… (S19): the selected change as a unified diff, to
    /// save.
    Patch(String),
    Closed,
}

pub struct FolderHistory {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    pub scope: Vec<PathBuf>,
    #[cfg_attr(not(test), allow(dead_code))]
    root: PathBuf,
    changes: Rc<RefCell<Vec<Change>>>,
    /// Every change, before the search (S19).
    all_changes: Vec<Change>,
    /// The selected change's files.
    files: Rc<RefCell<Vec<Entry>>>,
    reqs: Rc<RefCell<Vec<Req>>>,
    changes_list: WidgetId,
    files_list: WidgetId,
    buttons: Vec<WidgetId>,
    change: Option<usize>,
    file: Option<usize>,
    now: i64,
    offset: i32,
}

/// `path` from `root`, or whole.
fn shown(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .ok()
        .filter(|r| !r.as_os_str().is_empty())
        .map_or_else(|| path.display().to_string(), |r| r.display().to_string())
}

/// The window's title for `scope`.
pub fn title(root: &Path, scope: &[PathBuf]) -> String {
    match scope {
        [one] if one == root => "Local History: the project".to_string(),
        [one] => format!("Local History: {}", shown(root, one)),
        many => format!("Local History: {} files and folders", many.len()),
    }
}

fn column(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        gap: Size {
            width: LengthPercentage::length(0.0),
            height: LengthPercentage::length(gap),
        },
        min_size: Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }
}

fn row(gap: f32) -> Style {
    Style {
        flex_direction: FlexDirection::Row,
        align_items: AlignItems::CENTER,
        gap: Size {
            width: LengthPercentage::length(gap),
            height: LengthPercentage::length(0.0),
        },
        ..Default::default()
    }
}

/// A list in a bordered box, as tall as what's left.
fn list_box(tree: &mut WidgetTree, parent: WidgetId, list: ListView) -> WidgetId {
    let frame = tree.add_child(
        parent,
        Panel::new(Style {
            flex_grow: 1.0,
            min_size: Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(1.0),
                right: LengthPercentage::length(1.0),
                top: LengthPercentage::length(1.0),
                bottom: LengthPercentage::length(1.0),
            },
            ..column(0.0)
        })
        .border(1.0, theme::CONTROL_BORDER)
        .clipping(),
    );
    tree.add_child(frame, list)
}

impl FolderHistory {
    /// The history of `scope` (folders or files under `root`).
    pub fn show(
        tree: &mut WidgetTree,
        history: &History,
        root: &Path,
        scope: Vec<PathBuf>,
    ) -> Self {
        let changes = Rc::new(RefCell::new(history.changes(&scope)));
        let files: Rc<RefCell<Vec<Entry>>> = Rc::default();
        let reqs: Rc<RefCell<Vec<Req>>> = Rc::default();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |t| t.as_secs() as i64);
        let offset = oxide_ui::local_utc_offset();
        let ids: Rc<RefCell<Ids>> = Rc::default();
        let (c, f, r, i) = (changes.clone(), files.clone(), reqs.clone(), ids.clone());
        let root_shown = root.to_path_buf();
        let empty = changes.borrow().is_empty();
        let (overlay, choice) = Dialog::show_with(
            tree,
            &title(root, &scope),
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                let frame = tree.add_child(
                    body,
                    Panel::new(Style {
                        size: Size {
                            width: Dimension::length(W),
                            height: Dimension::length(H),
                        },
                        ..column(8.0)
                    }),
                );
                let bar = tree.add_child(frame, Panel::new(row(8.0)));
                let mut buttons = Vec::new();
                for (t, q) in [
                    ("Revert", Req::Revert),
                    ("Show Difference", Req::Diff),
                    ("Revert Selection", Req::RevertSelection),
                    ("Create Patch…", Req::Patch),
                ] {
                    let r = r.clone();
                    let b = Button::new(t).on_click(move |_| r.borrow_mut().push(q.clone()));
                    buttons.push(tree.add_child(bar, b));
                }
                if empty {
                    tree.add_child(
                        bar,
                        Label::new("No changes kept here yet").color(theme::UI_TEXT_SECONDARY),
                    );
                } else {
                    // Search the revisions' text (S19, IntelliJ's).
                    let r = r.clone();
                    tree.add_child(
                        bar,
                        oxide_ui::kit::widgets::TextField::new("Search the files' text")
                            .width(200.0)
                            .on_change(move |_, t| r.borrow_mut().push(Req::Search(t.to_string()))),
                    );
                }
                let panes = tree.add_child(
                    frame,
                    Panel::new(Style {
                        flex_grow: 1.0,
                        align_items: AlignItems::STRETCH,
                        min_size: Size {
                            width: LengthPercentageAuto::length(0.0),
                            height: LengthPercentageAuto::length(0.0),
                        },
                        ..row(8.0)
                    }),
                );
                let left = tree.add_child(
                    panes,
                    Panel::new(Style {
                        size: Size {
                            width: Dimension::length(360.0),
                            height: Dimension::auto(),
                        },
                        flex_shrink: 0.0,
                        ..column(0.0)
                    }),
                );
                let right = tree.add_child(
                    panes,
                    Panel::new(Style {
                        flex_grow: 1.0,
                        ..column(0.0)
                    }),
                );
                let (c2, r2) = (c.clone(), r.clone());
                let n = c.borrow().len();
                let changes_list = list_box(
                    tree,
                    left,
                    ListView::new(n, move |k| {
                        c2.borrow()
                            .get(k)
                            .map_or_else(String::new, |ch| change_text(ch, offset, now))
                    })
                    .labeled("Changes")
                    .on_select(move |_, k| r2.borrow_mut().push(Req::Change(k))),
                );
                let (f2, r3, r4) = (f.clone(), r.clone(), r.clone());
                let root2 = root_shown.clone();
                let files_list = list_box(
                    tree,
                    right,
                    ListView::new(0, move |k| {
                        f2.borrow().get(k).map_or_else(String::new, |e| {
                            format!("{}   {}", e.status(), shown(&root2, &e.path))
                        })
                    })
                    .labeled("Files")
                    .on_select(move |_, k| r3.borrow_mut().push(Req::File(k)))
                    .on_activate(move |_, k| {
                        let mut q = r4.borrow_mut();
                        q.push(Req::File(k));
                        q.push(Req::Diff);
                    }),
                );
                tree.set_focus(Some(changes_list));
                *i.borrow_mut() = (Some(changes_list), Some(files_list), buttons);
            })),
            &["Close"],
            0,
            0,
        );
        let (cl, fl, buttons) = std::mem::take(&mut *ids.borrow_mut());
        let all_changes = changes.borrow().clone();
        let mut w = Self {
            overlay,
            choice,
            scope,
            root: root.to_path_buf(),
            all_changes,
            changes,
            files,
            reqs,
            changes_list: cl.unwrap_or(overlay),
            files_list: fl.unwrap_or(overlay),
            buttons,
            change: None,
            file: None,
            now,
            offset,
        };
        if !w.changes.borrow().is_empty() {
            w.select_change(tree, 0);
        }
        w.enable(tree);
        w
    }

    /// Select the change starting at `at` in the log (Recent Changes'
    /// choice, S23), if it's listed.
    pub fn select_at(&mut self, tree: &mut WidgetTree, at: usize) {
        let k = self.changes.borrow().iter().position(|c| c.at == at);
        if let Some(k) = k {
            self.select_change(tree, k);
        }
    }

    /// The selected change's place in the log (tests).
    #[cfg(test)]
    pub fn selected_at(&self) -> Option<usize> {
        let k = self.change?;
        self.changes.borrow().get(k).map(|c| c.at)
    }

    fn select_change(&mut self, tree: &mut WidgetTree, k: usize) {
        self.change = Some(k);
        let entries = self
            .changes
            .borrow()
            .get(k)
            .map(|c| c.entries.clone())
            .unwrap_or_default();
        let n = entries.len();
        *self.files.borrow_mut() = entries;
        self.file = (n > 0).then_some(0);
        if let Some(l) = tree.get_mut::<ListView>(self.changes_list) {
            l.selected = Some(k);
            l.refresh();
        }
        if let Some(l) = tree.get_mut::<ListView>(self.files_list) {
            l.set_rows(n);
            l.selected = self.file;
        }
        for id in [self.changes_list, self.files_list] {
            let f = tree.frame(id);
            tree.invalidate(f);
        }
    }

    /// The buttons as what's selected allows: Revert with a change; Show
    /// Difference and Revert Selection with a file.
    fn enable(&self, tree: &mut WidgetTree) {
        let on = [
            self.change.is_some(),
            self.file.is_some(),
            self.file.is_some(),
            self.change.is_some(),
        ];
        for (b, on) in self.buttons.iter().zip(on) {
            if let Some(w) = tree.get_mut::<Button>(*b)
                && w.set_enabled(on)
            {
                let f = tree.frame(*b);
                tree.invalidate(f);
            }
        }
    }

    fn when(&self, time: u64) -> String {
        oxide_git::when(time as i64, self.offset, self.now)
    }

    /// Each frame: what it asks for. A diff or a revert closes it.
    pub fn sync(&mut self, tree: &mut WidgetTree, history: &History) -> Option<Outcome> {
        if self.choice.take().is_some() {
            tree.close_overlay(self.overlay);
            return Some(Outcome::Closed);
        }
        let reqs: Vec<Req> = self.reqs.borrow_mut().drain(..).collect();
        for r in reqs {
            if let Some(o) = self.handle(tree, history, r) {
                tree.close_overlay(self.overlay);
                return Some(o);
            }
        }
        None
    }

    fn handle(&mut self, tree: &mut WidgetTree, history: &History, r: Req) -> Option<Outcome> {
        match r {
            Req::Change(k) => {
                if self.change != Some(k) {
                    self.select_change(tree, k);
                }
            }
            Req::File(k) => self.file = Some(k),
            Req::Search(q) => {
                let q = q.trim().to_lowercase();
                let kept: Vec<Change> = if q.is_empty() {
                    self.all_changes.clone()
                } else {
                    let has = |r: &Option<crate::history::Revision>| {
                        r.as_ref()
                            .and_then(|r| history.text(r))
                            .is_some_and(|t| t.to_lowercase().contains(&q))
                    };
                    self.all_changes
                        .iter()
                        .filter(|c| c.entries.iter().any(|e| has(&e.after) || has(&e.before)))
                        .cloned()
                        .collect()
                };
                let n = kept.len();
                *self.changes.borrow_mut() = kept;
                if let Some(l) = tree.get_mut::<ListView>(self.changes_list) {
                    l.set_rows(n);
                }
                if n > 0 {
                    self.select_change(tree, 0);
                } else {
                    self.change = None;
                    self.file = None;
                    self.files.borrow_mut().clear();
                    if let Some(l) = tree.get_mut::<ListView>(self.files_list) {
                        l.set_rows(0);
                    }
                }
                self.enable(tree);
            }
            Req::Patch => {
                let c = self.changes.borrow().get(self.change?).cloned()?;
                let text =
                    |r: &Option<crate::history::Revision>| r.as_ref().and_then(|r| history.text(r));
                let mut patch = String::new();
                for e in &c.entries {
                    let rel = e
                        .path
                        .strip_prefix(&self.root)
                        .unwrap_or(&e.path)
                        .to_string_lossy()
                        .replace('\\', "/");
                    let (before, after) = (text(&e.before), text(&e.after));
                    patch.push_str(&oxide_git::patch::unified_text(
                        &rel,
                        before.as_deref(),
                        after.as_deref(),
                    ));
                }
                return Some(Outcome::Patch(patch));
            }
            Req::Diff => {
                let e = self.files.borrow().get(self.file?).cloned()?;
                let c = self.changes.borrow().get(self.change?).cloned()?;
                let text =
                    |r: &Option<crate::history::Revision>| r.as_ref().and_then(|r| history.text(r));
                let before_title = match &e.before {
                    Some(b) => format!("{} ({})", self.when(b.time), b.label),
                    None => "Didn't exist".to_string(),
                };
                let after_title = match &e.after {
                    Some(_) => format!("{} ({})", self.when(c.time), c.label),
                    None => format!("Deleted {} ({})", self.when(c.time), c.label),
                };
                return Some(Outcome::Diff {
                    path: e.path.clone(),
                    before: text(&e.before),
                    after: text(&e.after),
                    titles: (before_title, after_title),
                });
            }
            Req::Revert | Req::RevertSelection => {
                let c = self.changes.borrow().get(self.change?).cloned()?;
                let only: Option<Vec<PathBuf>> = (r == Req::RevertSelection).then(|| {
                    self.file
                        .and_then(|k| self.files.borrow().get(k).map(|e| e.path.clone()))
                        .into_iter()
                        .collect()
                });
                let what = if c.is_label {
                    format!("label '{}'", c.label)
                } else {
                    format!("before '{}'", c.label)
                };
                return Some(Outcome::Revert {
                    change: c,
                    scope: self.scope.clone(),
                    only,
                    what,
                });
            }
        }
        self.enable(tree);
        None
    }

    /// The rows as shown (tests): the changes', and the selected one's
    /// files'.
    #[cfg(test)]
    pub fn rows_for_tests(&self, tree: &mut WidgetTree) -> (Vec<String>, Vec<String>) {
        let _ = tree;
        let changes = self
            .changes
            .borrow()
            .iter()
            .map(|c| change_text(c, self.offset, self.now))
            .collect();
        let files = self
            .files
            .borrow()
            .iter()
            .map(|e| format!("{}   {}", e.status(), shown(&self.root, &e.path)))
            .collect();
        (changes, files)
    }

    /// Choose change `k` and file `f` and press a button (tests).
    #[cfg(test)]
    pub fn press_for_tests(
        &mut self,
        tree: &mut WidgetTree,
        change: usize,
        file: Option<usize>,
        button: &str,
    ) {
        self.select_change(tree, change);
        if let Some(f) = file {
            self.file = Some(f);
        }
        let q = match button {
            "Revert" => Req::Revert,
            "Revert Selection" => Req::RevertSelection,
            "Create Patch…" => Req::Patch,
            _ => match button.strip_prefix("search:") {
                Some(q) => Req::Search(q.to_string()),
                None => Req::Diff,
            },
        };
        self.reqs.borrow_mut().push(q);
    }
}

/// A change's row: when, why, and how many files (a label: its name).
pub(crate) fn change_text(c: &Change, offset: i32, now: i64) -> String {
    let when = oxide_git::when(c.time as i64, offset, now);
    if c.is_label {
        return format!("{when}   Label: {}", c.label);
    }
    let n = c.entries.len();
    let files = if n == 1 {
        c.entries[0]
            .path
            .file_name()
            .map_or_else(String::new, |f| f.to_string_lossy().into_owned())
    } else {
        format!("{n} files")
    };
    format!("{when}   {}   {files}", c.label)
}
