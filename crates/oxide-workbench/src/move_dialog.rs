//! Move's dialogs (F6). For files and folders in the Project tool window
//! (D-612), IntelliJ's "Move": what moves, "To directory", "Search for
//! references" and "Open moved files in editor", then Refactor or Cancel
//! (the language names it, e.g. "Move (Rust)").
//!
//! For a module's items (D-611), RustRover's "Move Module Items": the file
//! it's from, the file to move to (one that doesn't exist yet is
//! created), the module's items under "Items to move" (a type or trait
//! grouped with its impls, "struct Foo and impls"; those at the carets or
//! in the selection ticked), "Search for references", and Refactor,
//! Preview or Cancel. Refactor and Preview need another file and an item.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label, text_field, toggle};
use oxide_ui::kit::widgets::{Button, Dialog};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::{hstack, vstack};

use crate::language::MoveNode;

/// At most this many rows listed.
pub const MAX_ROWS: usize = 60;

/// What the dialog was left with: the items ticked (first bytes), the
/// file to move to as typed, and whether to search for references.
#[derive(Clone, Debug, PartialEq)]
pub struct Answer {
    pub items: Vec<usize>,
    pub target: String,
    pub search_references: bool,
}

/// A button pressed.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Refactor(Answer),
    Preview(Answer),
    Cancel,
}

/// One row: its label, the item's byte (a group's: none), whether it's a
/// group's child.
#[derive(Clone, Debug)]
struct Row {
    label: String,
    at: Option<usize>,
    child: bool,
    /// A group's rows: its children's indices.
    children: Vec<usize>,
}

#[derive(Default)]
struct Handles {
    ticks: Vec<State<bool>>,
    target: Option<State<String>>,
    search: Option<State<bool>>,
    /// Each group's tick as last seen, to follow a click on it.
    groups_seen: Vec<Cell<bool>>,
}

#[derive(Clone)]
struct Form {
    from: String,
    rows: Vec<Row>,
    checked: Vec<usize>,
    handles: Rc<RefCell<Handles>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.handles, &o.handles)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let initial = |r: &Row| match r.at {
            Some(a) => self.checked.contains(&a),
            None => r
                .children
                .iter()
                .all(|c| self.rows[*c].at.is_some_and(|a| self.checked.contains(&a))),
        };
        // A fixed pool, called in the same order each time.
        let ticks: Vec<State<bool>> = (0..MAX_ROWS)
            .map(|i| cx.state(|| self.rows.get(i).is_some_and(initial)))
            .collect();
        let from = self.from.clone();
        let target = cx.state(|| from);
        let search = cx.state(|| true);
        {
            let mut h = self.handles.borrow_mut();
            if h.groups_seen.is_empty() {
                h.groups_seen = (0..MAX_ROWS)
                    .map(|i| Cell::new(self.rows.get(i).is_some_and(initial)))
                    .collect();
            }
            // A group ticked or unticked: its children follow; a child
            // changed: the group shows whether all are.
            for (i, r) in self.rows.iter().enumerate() {
                if r.children.is_empty() {
                    continue;
                }
                let now = ticks[i].get();
                if now != h.groups_seen[i].get() {
                    for c in &r.children {
                        ticks[*c].set(now);
                    }
                    h.groups_seen[i].set(now);
                } else {
                    let all = r.children.iter().all(|c| ticks[*c].get());
                    if all != now {
                        ticks[i].set(all);
                        h.groups_seen[i].set(all);
                    }
                }
            }
            h.ticks = ticks.clone();
            h.target = Some(target);
            h.search = Some(search);
        }
        let rows: Vec<_> = self
            .rows
            .iter()
            .zip(&ticks)
            .map(|(r, t)| {
                let indent = if r.child { 22.0 } else { 0.0 };
                hstack![
                    label("").frame(Some(indent), None),
                    toggle(r.label.clone(), *t)
                ]
                .spacing(0.0)
            })
            .collect();
        vstack![
            hstack![
                label("From:").frame(Some(44.0), None),
                label(self.from.clone())
                    .secondary()
                    .wrap()
                    .frame(Some(540.0), None)
            ]
            .spacing(8.0),
            hstack![
                label("To:").frame(Some(44.0), None),
                text_field("File", target).width(540.0)
            ]
            .spacing(8.0),
            label("Items to move").size(12.0).secondary(),
            oxide_ui::kit::view::vstack(rows).spacing(4.0),
            toggle("Search for references", search),
        ]
        .spacing(10.0)
        .padding(4.0)
        .frame(Some(600.0), None)
    }
}

/// An open Move dialog.
pub struct MoveDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    handles: Rc<RefCell<Handles>>,
    rows: Vec<Row>,
    from: String,
}

impl MoveDialog {
    /// Show it for the module's items of the file at `from` (`nodes`,
    /// those whose bytes are in `checked` ticked).
    pub fn show(
        tree: &mut WidgetTree,
        from: &str,
        nodes: &[MoveNode],
        checked: Vec<usize>,
    ) -> Self {
        let mut rows: Vec<Row> = Vec::new();
        for n in nodes {
            if n.children.is_empty() {
                rows.push(Row {
                    label: n.label.clone(),
                    at: n.at,
                    child: false,
                    children: Vec::new(),
                });
            } else {
                let g = rows.len();
                rows.push(Row {
                    label: n.label.clone(),
                    at: None,
                    child: false,
                    children: Vec::new(),
                });
                for (label, at) in &n.children {
                    let i = rows.len();
                    rows.push(Row {
                        label: label.clone(),
                        at: Some(*at),
                        child: true,
                        children: Vec::new(),
                    });
                    rows[g].children.push(i);
                }
            }
        }
        rows.truncate(MAX_ROWS);
        let handles: Rc<RefCell<Handles>> = Rc::default();
        let form = Form {
            from: from.to_string(),
            rows: rows.clone(),
            checked,
            handles: handles.clone(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            "Move Module Items",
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
            rows,
            from: from.to_string(),
        }
    }

    /// Whether Refactor and Preview can go: another file, an item ticked.
    fn valid(&self, a: &Answer) -> bool {
        let t = a.target.trim();
        !a.items.is_empty() && !t.is_empty() && t != self.from
    }

    /// Each frame: the buttons enabled as it stands, and a button pressed,
    /// if one was (closing the dialog).
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Choice> {
        let a = self.answer();
        let valid = self.valid(&a);
        for i in [0, 1] {
            if let Some(b) = Dialog::button(tree, self.overlay, i)
                && tree
                    .get_mut::<Button>(b)
                    .is_some_and(|b| b.set_enabled(valid))
            {
                let f = tree.frame(b);
                tree.invalidate(f);
            }
        }
        let c = self.choice.take()?;
        if c != 2 && !valid {
            return None;
        }
        tree.close_overlay(self.overlay);
        Some(match c {
            0 => Choice::Refactor(a),
            1 => Choice::Preview(a),
            _ => Choice::Cancel,
        })
    }

    /// The items ticked, the target and the search as they stand.
    pub fn answer(&self) -> Answer {
        let h = self.handles.borrow();
        let items = self
            .rows
            .iter()
            .zip(&h.ticks)
            .filter(|(r, t)| r.at.is_some() && t.get())
            .filter_map(|(r, _)| r.at)
            .collect();
        Answer {
            items,
            target: h.target.map(|t| t.get()).unwrap_or_default(),
            search_references: h.search.is_none_or(|s| s.get()),
        }
    }

    /// Tick or untick row `i` (tests).
    #[cfg(test)]
    pub fn tick_for_tests(&self, i: usize, on: bool) {
        self.handles.borrow().ticks[i].set(on);
    }

    /// Type the target (tests).
    #[cfg(test)]
    pub fn target_for_tests(&self, path: &str) {
        if let Some(t) = self.handles.borrow().target {
            t.set(path.into());
        }
    }

    /// Press a button (tests).
    #[cfg(test)]
    pub fn choose_for_tests(&self, button: usize) {
        self.choice.set(Some(button));
    }
}

// ── Files and folders (D-612) ─────────────────────────────────────────────

/// What the files' dialog was left with: the folder as typed, whether to
/// search for references, whether to open the moved files.
#[derive(Clone, Debug, PartialEq)]
pub struct FilesAnswer {
    pub target: String,
    pub search_references: bool,
    pub open_in_editor: bool,
}

#[derive(Default)]
struct FilesHandles {
    target: Option<State<String>>,
    search: Option<State<bool>>,
    open: Option<State<bool>>,
}

#[derive(Clone)]
struct FilesForm {
    label: String,
    dir: String,
    handles: Rc<RefCell<FilesHandles>>,
}

impl PartialEq for FilesForm {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.handles, &o.handles)
    }
}

impl Component for FilesForm {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let dir = self.dir.clone();
        let target = cx.state(|| dir);
        let search = cx.state(|| true);
        let open = cx.state(|| false);
        {
            let mut h = self.handles.borrow_mut();
            h.target = Some(target);
            h.search = Some(search);
            h.open = Some(open);
        }
        vstack![
            label(self.label.clone()).wrap(),
            hstack![
                label("To directory:").frame(Some(96.0), None),
                text_field("Folder", target).width(480.0)
            ]
            .spacing(8.0),
            toggle("Search for references", search),
            toggle("Open moved files in editor", open),
        ]
        .spacing(10.0)
        .padding(4.0)
        .frame(Some(600.0), None)
    }
}

/// An open dialog moving files and folders.
pub struct MoveFilesDialog {
    pub overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    handles: Rc<RefCell<FilesHandles>>,
}

impl MoveFilesDialog {
    /// Show it: its title, what moves (`Move file …`), the folder it
    /// starts with.
    pub fn show(tree: &mut WidgetTree, title: &str, what: &str, dir: &str) -> Self {
        let handles: Rc<RefCell<FilesHandles>> = Rc::default();
        let form = FilesForm {
            label: what.to_string(),
            dir: dir.to_string(),
            handles: handles.clone(),
        };
        let (overlay, choice) = Dialog::show_with(
            tree,
            title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, form);
            })),
            &["Refactor", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            handles,
        }
    }

    /// Each frame: Refactor enabled while a folder is typed; the answer
    /// when Refactor is pressed (`Some(None)` for Cancel), closing it.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<FilesAnswer>> {
        let a = self.answer();
        let valid = !a.target.trim().is_empty();
        if let Some(b) = Dialog::button(tree, self.overlay, 0)
            && tree
                .get_mut::<Button>(b)
                .is_some_and(|b| b.set_enabled(valid))
        {
            let f = tree.frame(b);
            tree.invalidate(f);
        }
        let c = self.choice.take()?;
        if c == 0 && !valid {
            return None;
        }
        tree.close_overlay(self.overlay);
        Some((c == 0).then_some(a))
    }

    /// The folder and the choices as they stand.
    pub fn answer(&self) -> FilesAnswer {
        let h = self.handles.borrow();
        FilesAnswer {
            target: h.target.map(|t| t.get()).unwrap_or_default(),
            search_references: h.search.is_none_or(|s| s.get()),
            open_in_editor: h.open.is_some_and(|s| s.get()),
        }
    }

    /// Type the folder (tests).
    #[cfg(test)]
    pub fn target_for_tests(&self, path: &str) {
        if let Some(t) = self.handles.borrow().target {
            t.set(path.into());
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

    /// The files' dialog starts in the folder given, searching; Refactor
    /// needs a folder.
    #[test]
    fn files_dialog_answers() {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        let mut d = MoveFilesDialog::show(&mut tree, "Move", "Move file src/a.rs", "src");
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        oxide_ui::kit::view::flush(&mut tree);
        assert_eq!(
            d.answer(),
            FilesAnswer {
                target: "src".into(),
                search_references: true,
                open_in_editor: false,
            }
        );
        d.target_for_tests("  ");
        d.choose_for_tests(0);
        assert_eq!(d.sync(&mut tree), None, "no folder");
        d.target_for_tests("src/b");
        d.choose_for_tests(0);
        assert_eq!(
            d.sync(&mut tree).flatten().map(|a| a.target),
            Some("src/b".to_string())
        );
    }

    /// Groups tick their children; Refactor needs another file and an
    /// item.
    #[test]
    fn rows_groups_and_answers() {
        let mut tree = WidgetTree::new();
        let root = tree.add(oxide_ui::kit::widgets::Panel::new(Default::default()));
        tree.set_root(root);
        let nodes = vec![
            MoveNode {
                label: "struct Foo and impls".into(),
                at: None,
                children: vec![("struct Foo".into(), 10), ("impl Foo".into(), 30)],
            },
            MoveNode {
                label: "fn bar()".into(),
                at: Some(50),
                children: Vec::new(),
            },
        ];
        let mut d = MoveDialog::show(&mut tree, "/p/src/a.rs", &nodes, vec![50]);
        tree.layout((1200.0, 800.0), 1.0, &mut oxide_render::TextSystem::new());
        oxide_ui::kit::view::flush(&mut tree);
        let a = d.answer();
        assert_eq!(a.items, vec![50]);
        assert_eq!(a.target, "/p/src/a.rs");
        assert!(a.search_references);
        // The same file: nothing.
        d.choose_for_tests(0);
        assert_eq!(d.sync(&mut tree), None);
        // The group: both its children.
        d.tick_for_tests(0, true);
        oxide_ui::kit::view::flush(&mut tree);
        assert_eq!(d.answer().items, vec![10, 30, 50]);
        d.target_for_tests("/p/src/b.rs");
        d.choose_for_tests(1);
        let Some(Choice::Preview(a)) = d.sync(&mut tree) else {
            panic!("preview")
        };
        assert_eq!(a.target, "/p/src/b.rs");
    }
}
