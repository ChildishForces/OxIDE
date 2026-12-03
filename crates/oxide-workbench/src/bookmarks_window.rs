//! The Bookmarks tool window and bookmark lists (S23), IntelliJ's (⌘2):
//! the project's bookmarks in named lists, each a group of the tree, the
//! default list first ("Bookmarks" until renamed). A bookmark is its file
//! and line, its mnemonic and its description; a new one goes in the
//! default list. Right-click for a list's New List, Rename, Make Default
//! and Delete, and a bookmark's Move to, Edit Description and Remove;
//! Enter or a double-click goes to a bookmark.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow, Panel};
use oxide_ui::kit::{Action, WidgetId, WidgetTree, taffy};
use oxide_ui::tree::{FileTree, Node, TreeView};

use crate::{Anchor, ToolWindow, Workbench, project_view};

/// The list a bookmark is in when nothing says otherwise.
pub const DEFAULT_LIST: &str = "Bookmarks";

/// The tool window's toggle.
pub const TOGGLE: &str = "toolwindow.bookmarks";

/// A row of the tree.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Row {
    Root,
    List(String),
    Mark(PathBuf, usize),
}

/// What the window was asked (its rows' indices).
#[derive(Clone, Debug, PartialEq)]
enum Ask {
    Open(u32),
    Menu(u32, (f32, f32)),
}

/// What a menu's row does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MenuAct {
    NewList,
    RenameList(String),
    MakeDefault(String),
    DeleteList(String),
    MoveTo(PathBuf, usize, String),
    Describe(PathBuf, usize),
    Remove(PathBuf, usize),
}

/// The context menu open: its overlay, the row chosen and what each row does.
type OpenMenu = (WidgetId, Rc<Cell<Option<usize>>>, Vec<MenuAct>);

#[derive(Default)]
pub struct BookmarksWindow {
    view: Rc<Cell<Option<WidgetId>>>,
    asks: Rc<RefCell<Vec<Ask>>>,
    /// Each node's row, as last built, and what it was built from.
    rows: Vec<Row>,
    built: Option<u64>,
    menu: Option<OpenMenu>,
    /// A name or description being asked for: what for, and its dialog.
    prompt: Option<(MenuAct, crate::history_dialogs::TextDialog)>,
}

impl BookmarksWindow {
    pub fn tool_window(&self) -> ToolWindow {
        let (view, asks) = (self.view.clone(), self.asks.clone());
        ToolWindow {
            controls: crate::Controls::default(),
            id: "bookmarks".into(),
            title: "Bookmarks".into(),
            anchor: Anchor::LeftSplit,
            icon: Some(oxide_ui::icons::bookmark().clone()),
            stripe_label: "B".into(),
            keys: Some("cmd+2".into()),
            open: false,
            title_widget: None,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, _| {
                let (open, menu) = (asks.clone(), asks.clone());
                let empty = FileTree {
                    root: PathBuf::new(),
                    nodes: vec![node("", 0, Vec::new(), true)],
                    mounts: Vec::new(),
                };
                let mut v = TreeView::new(empty)
                    .on_open_node(move |_, n| open.borrow_mut().push(Ask::Open(n)))
                    .on_menu_node(move |_, n, at| menu.borrow_mut().push(Ask::Menu(n, at)));
                v.set_root_detail(String::new());
                let host = tree.add(Panel::new(taffy::Style {
                    flex_direction: taffy::FlexDirection::Column,
                    flex_grow: 1.0,
                    size: taffy::Size {
                        width: taffy::Dimension::percent(1.0),
                        height: taffy::Dimension::percent(1.0),
                    },
                    min_size: taffy::Size {
                        width: taffy::LengthPercentageAuto::length(0.0),
                        height: taffy::LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                }));
                let id = tree.add_child(host, v);
                view.set(Some(id));
                host
            }),
        }
    }
}

fn node(name: &str, parent: u32, children: Vec<u32>, is_dir: bool) -> Node {
    Node {
        name: name.into(),
        parent,
        children,
        is_dir,
        depth: if parent == 0 && !name.is_empty() {
            1
        } else {
            2
        },
        kind: None,
        unloaded: false,
        member: None,
        nested: false,
    }
}

impl Workbench {
    /// The list `path:line` is in.
    pub(crate) fn bookmark_list(&self, path: &Path, line: usize) -> String {
        self.bookmark_groups
            .iter()
            .find(|(p, l, _)| p == path && *l == line)
            .map_or_else(|| self.default_list(), |(.., g)| g.clone())
    }

    /// The default list: the first.
    pub(crate) fn default_list(&self) -> String {
        self.bookmark_lists
            .first()
            .cloned()
            .unwrap_or_else(|| DEFAULT_LIST.to_string())
    }

    /// The lists in order, the default first, every one a bookmark is in
    /// listed.
    fn lists(&self) -> Vec<String> {
        let mut lists = self.bookmark_lists.clone();
        if lists.is_empty() {
            lists.push(DEFAULT_LIST.to_string());
        }
        for (.., g) in &self.bookmark_groups {
            if !lists.contains(g) {
                lists.push(g.clone());
            }
        }
        lists
    }

    /// Each frame: the window's tree when the bookmarks changed, and what
    /// it was asked.
    pub(crate) fn sync_bookmarks_window(&mut self, tree: &mut WidgetTree) {
        let Some(view) = self.bookmarks_window.view.get() else {
            return;
        };
        let asks: Vec<Ask> = self.bookmarks_window.asks.borrow_mut().drain(..).collect();
        for a in asks {
            match a {
                Ask::Open(n) => {
                    if let Some(Row::Mark(p, l)) =
                        self.bookmarks_window.rows.get(n as usize).cloned()
                    {
                        let at = if l == project_view::WHOLE {
                            None
                        } else {
                            Some((l as u32, 0))
                        };
                        self.jump(tree, &p, at);
                    }
                }
                Ask::Menu(n, at) => self.bookmark_menu(tree, n, at),
            }
        }
        self.run_bookmark_menu(tree);
        // Built again when anything it shows changed.
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            self.bookmarks.hash(&mut h);
            self.bookmark_groups.hash(&mut h);
            self.bookmark_lists.hash(&mut h);
            self.bookmark_notes.hash(&mut h);
            self.mnemonics.hash(&mut h);
            h.finish()
        };
        if self.bookmarks_window.built == Some(key) {
            return;
        }
        self.bookmarks_window.built = Some(key);
        let (t, rows) = self.bookmarks_tree();
        // The project's module icon over it, a bookmark on each list, each
        // file's own icon on its bookmarks.
        let icons: Vec<Option<oxide_render::Icon>> = rows
            .iter()
            .map(|r| {
                Some(match r {
                    Row::Root => oxide_ui::icons::module().clone(),
                    Row::List(_) => oxide_ui::icons::bookmark().clone(),
                    Row::Mark(p, _) => self.file_icon(p),
                })
            })
            .collect();
        self.bookmarks_window.rows = rows;
        if let Some(v) = tree.get_mut::<TreeView>(view) {
            v.set_tree(t);
            v.set_node_icons(icons);
            v.expand_all();
        }
        let f = tree.frame(view);
        tree.invalidate(f);
    }

    /// The tree: each list (its bookmarks' count after it), then its
    /// bookmarks by file and line: `file.rs:12`, its mnemonic and its
    /// description.
    fn bookmarks_tree(&self) -> (FileTree, Vec<Row>) {
        let project = self
            .root_dir
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let mut nodes = vec![node(&project, 0, Vec::new(), true)];
        nodes[0].depth = 0;
        let mut rows = vec![Row::Root];
        let mut marks = self.bookmarks.clone();
        marks.sort();
        for list in self.lists() {
            let id = nodes.len() as u32;
            nodes[0].children.push(id);
            let mine: Vec<&(PathBuf, usize)> = marks
                .iter()
                .filter(|(p, l)| self.bookmark_list(p, *l) == list)
                .collect();
            let title = if list == self.default_list() {
                format!("{list} (default)")
            } else {
                list.clone()
            };
            nodes.push(node(&title, 0, Vec::new(), true));
            rows.push(Row::List(list.clone()));
            for (p, l) in mine {
                let k = nodes.len() as u32;
                nodes[id as usize].children.push(k);
                let file = p
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let mut label = if *l == project_view::WHOLE {
                    file
                } else {
                    format!("{file}:{}", l + 1)
                };
                if let Some((c, ..)) = self.mnemonics.iter().find(|(_, q, m)| q == p && m == l) {
                    label = format!("[{c}] {label}");
                }
                if let Some((.., d)) = self
                    .bookmark_notes
                    .iter()
                    .find(|(q, m, _)| q == p && m == l)
                {
                    label = format!("{label}  {d}");
                }
                nodes.push(node(&label, id, Vec::new(), false));
                rows.push(Row::Mark(p.clone(), *l));
            }
        }
        for n in &mut nodes {
            n.is_dir = !n.children.is_empty() || n.depth == 1;
        }
        (
            FileTree {
                root: self.root_dir.clone(),
                nodes,
                mounts: Vec::new(),
            },
            rows,
        )
    }

    /// A row's menu.
    fn bookmark_menu(&mut self, tree: &mut WidgetTree, n: u32, at: (f32, f32)) {
        let Some(row) = self.bookmarks_window.rows.get(n as usize).cloned() else {
            return;
        };
        let mut acts = Vec::new();
        let mut entries: Vec<MenuEntry> = Vec::new();
        let mut push = |title: String, act: MenuAct, acts: &mut Vec<MenuAct>| {
            acts.push(act);
            entries.push(MenuRow::new(title, acts.len() - 1).into());
        };
        match &row {
            Row::Root => push("New List…".into(), MenuAct::NewList, &mut acts),
            Row::List(l) => {
                push("New List…".into(), MenuAct::NewList, &mut acts);
                push("Rename…".into(), MenuAct::RenameList(l.clone()), &mut acts);
                if *l != self.default_list() {
                    push(
                        "Make Default".into(),
                        MenuAct::MakeDefault(l.clone()),
                        &mut acts,
                    );
                }
                push(
                    "Delete List".into(),
                    MenuAct::DeleteList(l.clone()),
                    &mut acts,
                );
            }
            Row::Mark(p, l) => {
                let here = self.bookmark_list(p, *l);
                for list in self.lists().into_iter().filter(|x| *x != here) {
                    push(
                        format!("Move to {list}"),
                        MenuAct::MoveTo(p.clone(), *l, list),
                        &mut acts,
                    );
                }
                push(
                    "Edit Description…".into(),
                    MenuAct::Describe(p.clone(), *l),
                    &mut acts,
                );
                push(
                    "Remove Bookmark".into(),
                    MenuAct::Remove(p.clone(), *l),
                    &mut acts,
                );
            }
        }
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, at, chosen.clone());
        self.bookmarks_window.menu = Some((menu, chosen, acts));
    }

    fn run_bookmark_menu(&mut self, tree: &mut WidgetTree) {
        // A name or description given.
        if let Some((act, dialog)) = &mut self.bookmarks_window.prompt
            && let Some(answer) = dialog.sync(tree)
        {
            let act = act.clone();
            self.bookmarks_window.prompt = None;
            if let Some((text, _)) = answer {
                self.bookmark_answer(tree, act, text);
            }
        }
        let Some((_, chosen, acts)) = &self.bookmarks_window.menu else {
            return;
        };
        let Some(i) = chosen.take() else {
            return;
        };
        let act = acts.get(i).cloned();
        self.bookmarks_window.menu = None;
        let Some(act) = act else {
            return;
        };
        match &act {
            MenuAct::NewList | MenuAct::RenameList(_) | MenuAct::Describe(..) => {
                let (title, start) = match &act {
                    MenuAct::NewList => ("New Bookmark List", String::new()),
                    MenuAct::RenameList(l) => ("Rename Bookmark List", l.clone()),
                    MenuAct::Describe(p, l) => (
                        "Bookmark Description",
                        self.bookmark_note(p, *l).unwrap_or_default().to_string(),
                    ),
                    _ => unreachable!(),
                };
                let prompt = if matches!(act, MenuAct::Describe(..)) {
                    "Description:"
                } else {
                    "Name:"
                };
                let d = crate::history_dialogs::TextDialog::show(
                    tree, title, prompt, &start, None, "OK",
                );
                self.bookmarks_window.prompt = Some((act, d));
            }
            _ => self.bookmark_answer(tree, act, String::new()),
        }
    }

    /// A menu's row done (with the name or description asked for).
    pub(crate) fn bookmark_answer(&mut self, tree: &mut WidgetTree, act: MenuAct, text: String) {
        match act {
            MenuAct::NewList => {
                if !text.is_empty() && !self.lists().contains(&text) {
                    let mut lists = self.lists();
                    lists.push(text);
                    self.bookmark_lists = lists;
                }
            }
            MenuAct::RenameList(old) => {
                if text.is_empty() || self.lists().contains(&text) {
                    return;
                }
                let mut lists = self.lists();
                for l in &mut lists {
                    if *l == old {
                        *l = text.clone();
                    }
                }
                self.bookmark_lists = lists;
                for g in &mut self.bookmark_groups {
                    if g.2 == old {
                        g.2 = text.clone();
                    }
                }
            }
            MenuAct::MakeDefault(list) => {
                // Those in no list stay in the old default.
                let old = self.default_list();
                for (p, l) in self.bookmarks.clone() {
                    if !self
                        .bookmark_groups
                        .iter()
                        .any(|(q, m, _)| *q == p && *m == l)
                    {
                        self.bookmark_groups.push((p, l, old.clone()));
                    }
                }
                let mut lists = self.lists();
                lists.retain(|l| *l != list);
                lists.insert(0, list.clone());
                self.bookmark_lists = lists;
                self.bookmark_groups.retain(|g| g.2 != list);
            }
            MenuAct::DeleteList(list) => {
                // Its bookmarks go with it, as IntelliJ's.
                let gone: Vec<(PathBuf, usize)> = self
                    .bookmarks
                    .iter()
                    .filter(|(p, l)| self.bookmark_list(p, *l) == list)
                    .cloned()
                    .collect();
                self.bookmarks.retain(|b| !gone.contains(b));
                self.mnemonics
                    .retain(|(_, p, l)| !gone.contains(&(p.clone(), *l)));
                self.bookmark_notes
                    .retain(|(p, l, _)| !gone.contains(&(p.clone(), *l)));
                let default = self.default_list();
                self.bookmark_groups.retain(|g| g.2 != list);
                let mut lists = self.lists();
                lists.retain(|l| *l != list);
                if list == default && lists.is_empty() {
                    lists.push(DEFAULT_LIST.to_string());
                }
                self.bookmark_lists = lists;
                for p in gone
                    .iter()
                    .map(|(p, _)| p.clone())
                    .collect::<std::collections::HashSet<_>>()
                {
                    self.push_bookmarks(tree, &p);
                }
            }
            MenuAct::MoveTo(p, l, list) => {
                self.bookmark_groups
                    .retain(|(q, m, _)| !(*q == p && *m == l));
                if list != self.default_list() {
                    self.bookmark_groups.push((p, l, list));
                }
            }
            MenuAct::Describe(p, l) => {
                self.bookmark_notes
                    .retain(|(q, m, _)| !(*q == p && *m == l));
                if !text.is_empty() {
                    self.bookmark_notes.push((p, l, text));
                }
            }
            MenuAct::Remove(p, l) => {
                self.bookmarks.retain(|b| *b != (p.clone(), l));
                self.mnemonics.retain(|(_, q, m)| !(*q == p && *m == l));
                self.bookmark_notes
                    .retain(|(q, m, _)| !(*q == p && *m == l));
                self.bookmark_groups
                    .retain(|(q, m, _)| !(*q == p && *m == l));
                self.push_bookmarks(tree, &p);
            }
        }
    }

    /// The window's rows, as last built (tests).
    #[cfg(test)]
    pub(crate) fn bookmarks_window_rows(&self) -> Vec<Row> {
        self.bookmarks_window.rows.clone()
    }

    /// The window's toggle action.
    pub fn bookmarks_window_action() -> Action {
        Action::new(TOGGLE)
    }
}
