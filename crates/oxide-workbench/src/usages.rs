//! Find Usages (⌥F7, D-099) and Find in Files' results (D-116) in the
//! Find tool window, as IntelliJ's (D-232): a tree of Targets (what was
//! searched) and the occurrences found, grouped as Unclassified (OxIDE
//! doesn't tell reads from writes yet), then the module, then each folder
//! (with a file level only where a folder has usages in several files);
//! each usage its line number and the code, coloured, the usage in bold.
//! A toolbar down the left (previous and next occurrence, expand and
//! collapse all, preview) and a preview of the selected usage's file on
//! the right. Enter or a double-click opens one.
//!
//! Each search's results are a tab in the window's header (D-199): a new
//! one replaces the current tab, unless it asks for a tab of its own
//! (Find in Files' "Open results in new tab"). Tabs close with their ×;
//! without any, the window is unavailable (its stripe button hidden).

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_render::{Icon, SpanStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{
    Axis, CodeStyler, IconBar, Label, Panel, Side, SplitOptions, TabBar, TabItem,
};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, TreeView};

use crate::{Anchor, ToolWindow, WorkbenchHandle};

/// The tool window's id (`toolwindow.find`).
pub const ID: &str = "find";

/// One usage: file, LSP position (line, UTF-16 columns of its start and
/// end on that line).
#[derive(Clone, Debug, PartialEq)]
pub struct Usage {
    pub path: PathBuf,
    pub line: u32,
    pub start: u32,
    pub end: u32,
}

/// What the results are: a symbol's usages, or a text's occurrences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Usages,
    Occurrences,
}

type Spans = Vec<(Range<usize>, SpanStyle)>;

/// How to run a tab's search again (Rerun, D-236): a symbol's usages from
/// where it was asked (its name, file, line and UTF-16 column), or Find in
/// Files' search.
#[derive(Clone, Debug)]
pub enum Rerun {
    Usages {
        name: String,
        path: PathBuf,
        line: u32,
        col: u32,
    },
    Occurrences(crate::find_in_files::Search),
}

/// A file type's icon, by its name.
pub type FileIconFor = Rc<dyn Fn(&str) -> Icon>;

/// One tab of results: its title, its tree, and per node: the usage it is
/// (a leaf), its icon, whether it has none, and its label's styles.
#[derive(Clone)]
struct Tab {
    title: String,
    /// How to run it again, if it can be.
    rerun: Option<Rerun>,
    /// A refactoring's preview (D-610): its tag, for Do Refactor.
    refactor: Option<u64>,
    tree: FileTree,
    usages: Vec<Option<Usage>>,
    icons: Vec<Option<Icon>>,
    iconless: Vec<bool>,
    spans: Vec<Option<Spans>>,
    /// Each node's file (a file's and its usages'), for file colours.
    files: Vec<Option<PathBuf>>,
    /// Nodes excluded from a refactoring (S23, IntelliJ's Exclude): shown
    /// struck through, left out by Do Refactor.
    excluded: Vec<bool>,
}

/// The results' tabs, and the one shown.
#[derive(Default)]
struct Tabs {
    tabs: Vec<Tab>,
    current: usize,
}

impl Tabs {
    fn tab(&self) -> Option<&Tab> {
        self.tabs.get(self.current)
    }
}

enum TabRequest {
    Select(usize),
    Close(usize),
    /// Dragged to a new place: from, to (D-344).
    Reorder(usize, usize),
}

/// The toolbar's buttons, top to bottom.
const RERUN: usize = 0;
const PREV: usize = 1;
const NEXT: usize = 2;
const EXPAND: usize = 3;
const COLLAPSE: usize = 4;
const PREVIEW: usize = 5;

/// A right-click on a row: its node and where.
type MenuAt = (u32, (f32, f32));
/// A row menu open: its overlay and the row chosen.
type OpenMenu = (WidgetId, Rc<Cell<Option<usize>>>);

#[derive(Default)]
pub struct Usages {
    tabs: Rc<RefCell<Tabs>>,
    /// The results' tree.
    view: Rc<Cell<Option<WidgetId>>>,
    /// The header's tab bar, and its clicks.
    bar: Rc<Cell<Option<WidgetId>>>,
    requests: Rc<RefCell<Vec<TabRequest>>>,
    /// The toolbar, and its clicks.
    toolbar: Rc<Cell<Option<WidgetId>>>,
    tools: Rc<RefCell<Vec<usize>>>,
    /// The split between the tree and the preview, the preview's box and
    /// its placeholder.
    split: Rc<Cell<Option<WidgetId>>>,
    preview_box: Rc<Cell<Option<WidgetId>>>,
    placeholder: Rc<Cell<Option<WidgetId>>>,
    handle: Rc<RefCell<Option<WorkbenchHandle>>>,
    /// Colours code by language (the usages' lines).
    styler: RefCell<Option<CodeStyler>>,
    file_icon: RefCell<Option<FileIconFor>>,
    /// Files' scope colours (S19), while File Colors are used in search.
    tint: RefCell<Option<crate::scopes::FileTint>>,
    /// The preview's editor and its file, and the usage it shows.
    preview: RefCell<Option<(WidgetId, PathBuf)>>,
    previewed: RefCell<Option<Usage>>,
    preview_off: Cell<bool>,
    /// Rerun was clicked: the current tab's search, for the workbench.
    rerun: RefCell<Option<Rerun>>,
    /// A refactoring preview's Do Refactor and Cancel (D-610), and their
    /// clicks (true: Do Refactor).
    footer: Rc<Cell<Option<WidgetId>>>,
    refactor_clicks: Rc<RefCell<Vec<bool>>>,
    /// A right-click on a row (S23), and the menu it opened with its row
    /// chosen.
    menu_at: Rc<RefCell<Option<MenuAt>>>,
    menu: RefCell<Option<OpenMenu>>,
}

fn fill_column() -> Style {
    Style {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::percent(1.0),
        },
        ..Default::default()
    }
}

fn empty_tree() -> FileTree {
    FileTree {
        root: PathBuf::new(),
        nodes: vec![Node {
            name: "".into(),
            parent: 0,
            children: Vec::new(),
            is_dir: true,
            depth: 0,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        }],
        mounts: Vec::new(),
    }
}

impl Usages {
    pub fn action() -> Action {
        Action(format!("toolwindow.{ID}").into())
    }

    /// The Find tool window (bottom, ⌘3 as in IntelliJ).
    pub fn tool_window(&self) -> ToolWindow {
        let (tabs, view_cell) = (self.tabs.clone(), self.view.clone());
        let (bar_cell, requests) = (self.bar.clone(), self.requests.clone());
        let (toolbar_cell, tools) = (self.toolbar.clone(), self.tools.clone());
        let (split_cell, box_cell, placeholder_cell) = (
            self.split.clone(),
            self.preview_box.clone(),
            self.placeholder.clone(),
        );
        let handle_cell = self.handle.clone();
        let (footer_cell, clicks) = (self.footer.clone(), self.refactor_clicks.clone());
        let menus = self.menu_at.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: ID.into(),
            title: "Find".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_find().clone()),
            stripe_label: "F".into(),
            keys: Some("cmd+3".into()),
            open: false,
            // The results' tabs, in the header.
            title_widget: None,
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let row = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                    flex_grow: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::auto(),
                    },
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::auto(),
                        height: Dimension::percent(1.0),
                    },
                    ..Default::default()
                }));
                let (sel, close, moved) = (requests.clone(), requests.clone(), requests.clone());
                let bar = tree.add_child(
                    row,
                    TabBar::new()
                        .inline()
                        .small()
                        .on_select(move |_, i| sel.borrow_mut().push(TabRequest::Select(i)))
                        .on_close(move |_, i| close.borrow_mut().push(TabRequest::Close(i)))
                        .on_reorder(move |_, a, b| {
                            moved.borrow_mut().push(TabRequest::Reorder(a, b))
                        }),
                );
                bar_cell.set(Some(bar));
                row
            })),
            // The toolbar | the tree | the preview.
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                handle_cell.replace(Some(wb.clone()));
                // A hairline under the header (D-235), then the toolbar,
                // the tree and the preview.
                let column = tree.add(Panel::new(fill_column()));
                tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::percent(1.0),
                            height: Dimension::length(1.0),
                        },
                        ..Default::default()
                    })
                    .background(theme::SHELL),
                );
                let row = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Row,
                        flex_grow: 1.0,
                        min_size: oxide_ui::kit::taffy::Size {
                            width: LengthPercentageAuto::length(0.0),
                            height: LengthPercentageAuto::length(0.0),
                        },
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::percent(1.0),
                            height: Dimension::auto(),
                        },
                        ..Default::default()
                    }),
                );
                let side = tree.add_child(
                    row,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                            right: oxide_ui::kit::taffy::LengthPercentage::length(2.0),
                            top: oxide_ui::kit::taffy::LengthPercentage::length(2.0),
                            bottom: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                        },
                        ..Default::default()
                    })
                    // Short of room (a refactoring's buttons below): cut off.
                    .clipping(),
                );
                let t = tools.clone();
                let mut bar = IconBar::new(vec![
                    (oxide_ui::icons::refresh().clone(), "Rerun".into()),
                    (
                        oxide_ui::icons::general_move_up().clone(),
                        "Previous Occurrence  ⌥⌘↑".into(),
                    ),
                    (
                        oxide_ui::icons::general_move_down().clone(),
                        "Next Occurrence  ⌥⌘↓".into(),
                    ),
                    (
                        oxide_ui::icons::general_expand_all().clone(),
                        "Expand All  ⌘=".into(),
                    ),
                    (
                        oxide_ui::icons::general_collapse_all().clone(),
                        "Collapse All  ⌘-".into(),
                    ),
                    (oxide_ui::icons::preview().clone(), "Preview Source".into()),
                ])
                .vertical()
                .groups(&[1, 2, 2, 1])
                .on_click(move |_, i| t.borrow_mut().push(i));
                bar.set_on(PREVIEW, true);
                toolbar_cell.set(Some(tree.add_child(side, bar)));
                // The tree.
                let list_box = tree.add(Panel::new(fill_column()));
                let (opening, handle) = (tabs.clone(), wb.clone());
                let mut view =
                    TreeView::new(empty_tree())
                        .expanding()
                        .on_open_node(move |_, node| {
                            let t = opening.borrow();
                            if let Some(Some(u)) = t.tab().and_then(|t| t.usages.get(node as usize))
                            {
                                handle.open_at(u.path.clone(), (u.line, u.start));
                            }
                        });
                // A refactoring preview's row: Exclude or Include (S23).
                let menu = menus.clone();
                view = view.on_menu_node(move |_, node, at| {
                    *menu.borrow_mut() = Some((node, at));
                });
                view.set_hide_root(true);
                view_cell.set(Some(tree.add_child(list_box, view)));
                // The preview: the selected usage's file, or a hint.
                let preview_box =
                    tree.add(Panel::new(fill_column()).background(theme::BG).clipping());
                let hint = tree.add_child(
                    preview_box,
                    Label::new("Select item to preview")
                        .color(theme::TEXT_MUTED)
                        .with_style(Style {
                            margin: oxide_ui::kit::taffy::Rect {
                                left: LengthPercentageAuto::auto(),
                                right: LengthPercentageAuto::auto(),
                                top: LengthPercentageAuto::auto(),
                                bottom: LengthPercentageAuto::auto(),
                            },
                            ..Default::default()
                        }),
                );
                placeholder_cell.set(Some(hint));
                box_cell.set(Some(preview_box));
                let split = oxide_ui::kit::widgets::split(
                    tree,
                    row,
                    list_box,
                    preview_box,
                    SplitOptions {
                        min: 160.0,
                        // A hairline, grabbed a little either side (D-236).
                        line: theme::SHELL.into(),
                        grab: 10.0,
                        ..SplitOptions::new(Axis::Horizontal, Side::Trailing, 560.0)
                    },
                );
                split_cell.set(Some(split));
                // A refactoring preview's buttons (D-610), IntelliJ's.
                let footer = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Row,
                        flex_shrink: 0.0,
                        gap: oxide_ui::kit::taffy::Size {
                            width: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                            height: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                        },
                        padding: oxide_ui::kit::taffy::Rect {
                            left: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                            right: oxide_ui::kit::taffy::LengthPercentage::length(8.0),
                            top: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                            bottom: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                        },
                        ..Default::default()
                    }),
                );
                let (go, stop) = (clicks.clone(), clicks.clone());
                tree.add_child(
                    footer,
                    oxide_ui::kit::widgets::Button::new("Do Refactor")
                        .on_click(move |_| go.borrow_mut().push(true)),
                );
                tree.add_child(
                    footer,
                    oxide_ui::kit::widgets::Button::new("Cancel")
                        .on_click(move |_| stop.borrow_mut().push(false)),
                );
                tree.set_hidden(footer, true);
                footer_cell.set(Some(footer));
                column
            }),
        }
    }

    /// How usages' code is coloured (by language) and files' icons, for
    /// the next results.
    pub fn set_looks(&self, styler: CodeStyler, file_icon: FileIconFor) {
        self.styler.replace(Some(styler));
        self.file_icon.replace(Some(file_icon));
    }

    /// Files' scope colours for the next results (`None`: none).
    pub fn set_tint(&self, tint: Option<crate::scopes::FileTint>) {
        self.tint.replace(tint);
    }

    /// The current tab's search, to run again (D-236).
    pub fn set_rerun(&self, tree: &mut WidgetTree, rerun: Rerun) {
        {
            let mut t = self.tabs.borrow_mut();
            let i = t.current;
            if let Some(tab) = t.tabs.get_mut(i) {
                tab.rerun = Some(rerun);
            }
        }
        self.refresh_rerun(tree);
    }

    /// Rerun clicked: the search to run again (its results replace the
    /// current tab).
    pub fn take_rerun(&self) -> Option<Rerun> {
        self.rerun.take()
    }

    /// Rerun is enabled for a tab that can run again.
    fn refresh_rerun(&self, tree: &mut WidgetTree) {
        let can = self.tabs.borrow().tab().is_some_and(|t| t.rerun.is_some());
        if let Some(bar) = self.toolbar.get()
            && let Some(b) = tree.get_mut_quiet::<IconBar>(bar)
            && let Some(r) = b.set_enabled(RERUN, can)
        {
            tree.invalidate(r);
        }
    }

    /// Show `usages` of `name` (sorted as they should appear). `text_of`
    /// gives a file's text (an open editor's, else the disk's).
    pub fn show(
        &self,
        tree: &mut WidgetTree,
        name: &str,
        usages: Vec<Usage>,
        root: &Path,
        text_of: &dyn Fn(&Path) -> Option<String>,
    ) {
        self.show_titled(tree, Kind::Usages, name, usages, root, text_of, false);
    }

    /// [`show`](Self::show) for either kind: Find in Files' results
    /// (D-116) are occurrences, in a new tab if `new_tab`.
    #[allow(clippy::too_many_arguments)]
    pub fn show_titled(
        &self,
        tree: &mut WidgetTree,
        kind: Kind,
        name: &str,
        usages: Vec<Usage>,
        root: &Path,
        text_of: &dyn Fn(&Path) -> Option<String>,
        new_tab: bool,
    ) {
        let styler = self.styler.borrow().clone();
        let file_icon = self.file_icon.borrow().clone();
        let tab = build(
            kind,
            name,
            &usages,
            root,
            text_of,
            styler.as_ref(),
            file_icon.as_ref(),
        );
        {
            let mut t = self.tabs.borrow_mut();
            if new_tab || t.tabs.is_empty() {
                t.tabs.push(tab);
                t.current = t.tabs.len() - 1;
            } else {
                let i = t.current;
                t.tabs[i] = tab;
            }
        }
        self.refresh(tree);
    }

    /// A refactoring's preview (D-610), IntelliJ's: `usages` in a tab of
    /// their own titled `name`, with Do Refactor and Cancel under them;
    /// `tag` comes back from `take_refactor`.
    #[allow(clippy::too_many_arguments)]
    pub fn show_refactoring(
        &self,
        tree: &mut WidgetTree,
        name: &str,
        usages: Vec<Usage>,
        root: &Path,
        text_of: &dyn Fn(&Path) -> Option<String>,
        tag: u64,
    ) {
        self.show_titled(tree, Kind::Usages, name, usages, root, text_of, true);
        {
            let mut t = self.tabs.borrow_mut();
            let i = t.current;
            if let Some(tab) = t.tabs.get_mut(i) {
                tab.refactor = Some(tag);
                tab.title = format!("Refactoring Preview: {name}");
            }
        }
        self.refresh(tree);
    }

    /// Do Refactor (true) or Cancel pressed under a refactoring preview:
    /// its tag, and the usages excluded from it; the tab closes either way.
    pub fn take_refactor(&self, tree: &mut WidgetTree) -> Option<(u64, bool, Vec<Usage>)> {
        let go = self.refactor_clicks.borrow_mut().pop()?;
        self.refactor_clicks.borrow_mut().clear();
        let (tag, excluded) = {
            let mut t = self.tabs.borrow_mut();
            let i = t.current;
            let tag = t.tabs.get(i).and_then(|tab| tab.refactor)?;
            let tab = t.tabs.remove(i);
            t.current = t.current.min(t.tabs.len().saturating_sub(1));
            let excluded: Vec<Usage> = tab
                .usages
                .iter()
                .zip(&tab.excluded)
                .filter(|(_, x)| **x)
                .filter_map(|(u, _)| u.clone())
                .collect();
            (tag, excluded)
        };
        self.refresh(tree);
        Some((tag, go, excluded))
    }

    /// Whether the current tab is a refactoring's preview and its tree has
    /// the focus (its Delete excludes).
    pub fn refactoring_focused(&self, tree: &WidgetTree) -> bool {
        let refactoring = self
            .tabs
            .borrow()
            .tab()
            .is_some_and(|t| t.refactor.is_some());
        refactoring && self.view.get().is_some_and(|v| tree.focused() == Some(v))
    }

    /// Exclude the selected row (and what's under it) from the refactoring,
    /// or include it again if it's excluded (S23, IntelliJ's Exclude).
    pub fn toggle_excluded(&self, tree: &mut WidgetTree) {
        let Some(id) = self.view.get() else { return };
        let Some(node) = tree
            .get_mut_quiet::<TreeView>(id)
            .map(|v| v.selected_node())
        else {
            return;
        };
        self.set_excluded(tree, node, None);
    }

    /// Exclude `node` and what's under it (`Some(true)`), include them, or
    /// (`None`) the opposite of what it is.
    fn set_excluded(&self, tree: &mut WidgetTree, node: u32, to: Option<bool>) {
        let spans = {
            let mut t = self.tabs.borrow_mut();
            let i = t.current;
            let Some(tab) = t.tabs.get_mut(i).filter(|t| t.refactor.is_some()) else {
                return;
            };
            if tab.excluded.len() != tab.usages.len() {
                tab.excluded = vec![false; tab.usages.len()];
            }
            let Some(&was) = tab.excluded.get(node as usize) else {
                return;
            };
            let on = to.unwrap_or(!was);
            let mut stack = vec![node];
            while let Some(n) = stack.pop() {
                if let Some(x) = tab.excluded.get_mut(n as usize) {
                    *x = on;
                }
                if let Some(nd) = tab.tree.nodes.get(n as usize) {
                    stack.extend(nd.children.iter().copied());
                }
            }
            // A file whose usages are all excluded is too; one with any
            // included isn't.
            for f in 0..tab.tree.nodes.len() {
                let children = &tab.tree.nodes[f].children;
                if f > 0 && !children.is_empty() {
                    let all = children.iter().all(|c| tab.excluded[*c as usize]);
                    tab.excluded[f] = all;
                }
            }
            shown_spans(tab)
        };
        if let Some(id) = self.view.get()
            && let Some(v) = tree.get_mut::<TreeView>(id)
        {
            v.set_node_spans(spans);
            let f = tree.frame(id);
            tree.invalidate(f);
        }
    }

    /// The row menu (Exclude / Include) on a refactoring preview's row.
    pub fn sync_menu(&self, tree: &mut WidgetTree) {
        if let Some((node, at)) = self.menu_at.borrow_mut().take() {
            let excluded = {
                let t = self.tabs.borrow();
                match t.tab() {
                    Some(tab) if tab.refactor.is_some() => {
                        tab.excluded.get(node as usize).copied().unwrap_or(false)
                    }
                    _ => return,
                }
            };
            if let Some(id) = self.view.get()
                && let Some(v) = tree.get_mut::<TreeView>(id)
            {
                v.select_node(node);
            }
            let title = if excluded { "Include" } else { "Exclude" };
            let row = oxide_ui::kit::widgets::MenuRow::new(title, 0).keys("⌫");
            let chosen: Rc<Cell<Option<usize>>> = Rc::default();
            let m = oxide_ui::kit::widgets::ContextMenu::show(
                tree,
                vec![oxide_ui::kit::widgets::MenuEntry::Item(row)],
                at,
                chosen.clone(),
            );
            *self.menu.borrow_mut() = Some((m, chosen));
        }
        let open = self.menu.borrow_mut().take();
        if let Some((m, chosen)) = open {
            if chosen.get().is_some() {
                tree.close_overlay(m);
                self.toggle_excluded(tree);
            } else if tree.is_overlay(m) {
                *self.menu.borrow_mut() = Some((m, chosen));
            }
        }
    }

    /// Exclude usage `u` of the current tab (tests).
    #[cfg(test)]
    pub fn exclude_usage_for_tests(&self, tree: &mut WidgetTree, u: &Usage) {
        let node = self
            .tabs
            .borrow()
            .tab()
            .and_then(|t| t.usages.iter().position(|x| x.as_ref() == Some(u)));
        if let Some(n) = node {
            self.set_excluded(tree, n as u32, Some(true));
        }
    }

    /// Press Do Refactor or Cancel (tests).
    #[cfg(test)]
    pub fn press_refactor_for_tests(&self, go: bool) {
        self.refactor_clicks.borrow_mut().push(go);
    }

    /// Show the current tab's tree (all open, the first usage selected)
    /// and the tabs.
    fn refresh(&self, tree: &mut WidgetTree) {
        let (tab, items, current) = {
            let t = self.tabs.borrow();
            let items: Vec<TabItem> = t
                .tabs
                .iter()
                .map(|tab| TabItem {
                    title: tab.title.clone(),
                    ..Default::default()
                })
                .collect();
            (t.tab().cloned(), items, t.current)
        };
        let refactoring = tab.as_ref().is_some_and(|t| t.refactor.is_some());
        if let Some(id) = self.view.get()
            && let Some(view) = tree.get_mut_quiet::<TreeView>(id)
        {
            let tab = tab.unwrap_or_else(|| Tab {
                title: String::new(),
                rerun: None,
                refactor: None,
                tree: empty_tree(),
                usages: vec![None],
                icons: vec![None],
                iconless: vec![true],
                spans: vec![None],
                files: vec![None],
                excluded: vec![false],
            });
            view.set_tree(tab.tree.clone());
            // Files' scope colours (S19), by the rows' paths in the tree.
            let tint = self.tint.borrow().clone();
            view.set_tints(tint.map(|tint| {
                let by_path: std::collections::HashMap<String, PathBuf> = (0..tab.files.len())
                    .filter_map(|i| Some((tab.tree.path(i as u32), tab.files[i].clone()?)))
                    .collect();
                let f: oxide_ui::tree::TintFor = Rc::new(move |p: &str, _| {
                    by_path.get(p).and_then(|f| tint(f)).map(|t| t.get())
                });
                f
            }));
            view.set_node_icons(tab.icons.clone());
            view.set_iconless(tab.iconless.clone());
            view.set_node_spans(shown_spans(&tab));
            view.expand_all();
            if let Some(first) = tab.usages.iter().position(Option::is_some) {
                view.select_node(first as u32);
            }
            let f = tree.frame(id);
            tree.invalidate(f);
        }
        if let Some(bar) = self.bar.get()
            && let Some(b) = tree.get_mut::<TabBar>(bar)
        {
            let selected = (!items.is_empty()).then_some(current);
            let r = b.set_tabs(items, selected);
            tree.invalidate(r);
        }
        // A refactoring preview's buttons, while it shows.
        if let Some(f) = self.footer.get()
            && tree.is_hidden(f) == refactoring
        {
            tree.set_hidden(f, !refactoring);
            tree.set_needs_layout();
        }
        self.refresh_rerun(tree);
    }

    /// Each frame: switch or close tabs, and the toolbar's buttons.
    pub fn sync(&self, tree: &mut WidgetTree) {
        let requests: Vec<TabRequest> = self.requests.borrow_mut().drain(..).collect();
        if !requests.is_empty() {
            {
                let mut t = self.tabs.borrow_mut();
                for r in requests {
                    match r {
                        TabRequest::Select(i) if i < t.tabs.len() => t.current = i,
                        TabRequest::Close(i) if i < t.tabs.len() => {
                            t.tabs.remove(i);
                            if t.current > i || t.current >= t.tabs.len() {
                                t.current = t.current.saturating_sub(1);
                            }
                        }
                        TabRequest::Reorder(from, to) => {
                            let current = Some(t.current);
                            let t = &mut *t;
                            t.current = crate::editors::move_tab(&mut t.tabs, current, from, to)
                                .unwrap_or(0);
                        }
                        _ => {}
                    }
                }
            }
            self.refresh(tree);
        }
        let tools: Vec<usize> = self.tools.borrow_mut().drain(..).collect();
        for b in tools {
            self.tool(tree, b);
        }
    }

    /// A toolbar button.
    fn tool(&self, tree: &mut WidgetTree, button: usize) {
        let Some(id) = self.view.get() else { return };
        match button {
            RERUN => {
                let r = self.tabs.borrow().tab().and_then(|t| t.rerun.clone());
                self.rerun.replace(r);
            }
            PREV | NEXT => self.step(tree, button == NEXT),
            EXPAND | COLLAPSE => {
                if let Some(v) = tree.get_mut_quiet::<TreeView>(id) {
                    if button == EXPAND {
                        v.expand_all();
                    } else {
                        v.collapse_all();
                    }
                }
                let f = tree.frame(id);
                tree.invalidate(f);
            }
            PREVIEW => {
                let on = self.preview_off.get();
                self.preview_off.set(!on);
                if let Some(bar) = self.toolbar.get()
                    && let Some(b) = tree.get_mut_quiet::<IconBar>(bar)
                    && let Some(r) = b.set_on(PREVIEW, on)
                {
                    tree.invalidate(r);
                }
                if let Some(split) = self.split.get() {
                    oxide_ui::kit::widgets::set_pane_visible(tree, split, on, true);
                }
            }
            _ => {}
        }
    }

    /// Previous or next occurrence (⌥⌘↑/↓): select it and open it.
    pub fn step(&self, tree: &mut WidgetTree, forward: bool) {
        let Some(id) = self.view.get() else { return };
        let target = {
            let t = self.tabs.borrow();
            let Some(tab) = t.tab() else { return };
            let at = tree
                .get_mut_quiet::<TreeView>(id)
                .map_or(0, |v| v.selected_node() as usize);
            // Nodes are numbered in the order they're shown.
            let ids: Vec<usize> = (0..tab.usages.len())
                .filter(|&i| tab.usages[i].is_some())
                .collect();
            let next = if forward {
                ids.iter().find(|&&i| i > at).or(ids.first())
            } else {
                ids.iter().rev().find(|&&i| i < at).or(ids.last())
            };
            next.map(|&i| (i, tab.usages[i].clone()))
        };
        let Some((node, Some(u))) = target else {
            return;
        };
        if let Some(v) = tree.get_mut_quiet::<TreeView>(id) {
            v.select_node(node as u32);
        }
        let f = tree.frame(id);
        tree.invalidate(f);
        if let Some(h) = self.handle.borrow().as_ref() {
            h.open_at(u.path.clone(), (u.line, u.start));
        }
    }

    /// Whether there are results (else the window is unavailable).
    pub fn has_tabs(&self) -> bool {
        !self.tabs.borrow().tabs.is_empty()
    }

    /// The preview follows the selection: returns a usage whose file needs
    /// an editor made (by the workbench, with its highlighting; then
    /// [`set_preview_editor`](Self::set_preview_editor)). Within the file
    /// shown, it just moves to the usage.
    pub fn sync_preview(&self, tree: &mut WidgetTree) -> Option<Usage> {
        let wanted = if self.preview_off.get() {
            None
        } else {
            let id = self.view.get()?;
            let node = tree.get_mut_quiet::<TreeView>(id)?.selected_node() as usize;
            let t = self.tabs.borrow();
            t.tab().and_then(|t| t.usages.get(node).cloned().flatten())
        };
        if *self.previewed.borrow() == wanted {
            return None;
        }
        self.previewed.replace(wanted.clone());
        let Some(u) = wanted else {
            if let Some((e, _)) = self.preview.take() {
                tree.remove(e);
            }
            if let Some(h) = self.placeholder.get() {
                tree.set_hidden(h, false);
            }
            return None;
        };
        let same = self
            .preview
            .borrow()
            .as_ref()
            .map(|(e, p)| (*e, p == &u.path));
        match same {
            Some((e, true)) => {
                Self::point_at(tree, e, &u);
                None
            }
            _ => {
                if let Some((e, _)) = self.preview.take() {
                    tree.remove(e);
                }
                Some(u)
            }
        }
    }

    /// The preview's editor for `u`'s file (read-only), at `u`.
    pub fn set_preview_editor(&self, tree: &mut WidgetTree, editor: EditorView, u: &Usage) {
        let Some(b) = self.preview_box.get() else {
            return;
        };
        if let Some(h) = self.placeholder.get() {
            tree.set_hidden(h, true);
        }
        let e = tree.add_child(b, editor);
        self.preview.replace(Some((e, u.path.clone())));
        Self::point_at(tree, e, u);
        let f = tree.frame(b);
        tree.invalidate(f);
    }

    /// The preview's editor and file, if it shows one.
    pub fn preview(&self) -> Option<(WidgetId, PathBuf)> {
        self.preview.borrow().clone()
    }

    /// The usage selected and centred in the preview.
    fn point_at(tree: &mut WidgetTree, e: WidgetId, u: &Usage) {
        if let Some(v) = tree.get_mut::<EditorView>(e) {
            v.go_to(u.line, u.start);
            let end = v.buffer.char_at_utf16(u.line, u.end);
            v.buffer.set_caret(end, true);
        }
    }

    /// The current tab's title and refactoring tag, if it's a preview's
    /// (tests).
    #[cfg(test)]
    pub fn refactor_tab_for_tests(&self) -> Option<(String, u64)> {
        let t = self.tabs.borrow();
        let tab = t.tabs.get(t.current)?;
        Some((tab.title.clone(), tab.refactor?))
    }

    /// The current tab's title and usages (tests).
    #[cfg(test)]
    pub fn current_for_tests(&self) -> Option<(String, Vec<Usage>)> {
        let t = self.tabs.borrow();
        let tab = t.tabs.get(t.current)?;
        Some((
            tab.title.clone(),
            tab.usages.iter().flatten().cloned().collect(),
        ))
    }

    /// How many tabs of results there are.
    #[cfg(test)]
    fn tab_count(&self) -> usize {
        self.tabs.borrow().tabs.len()
    }

    /// The tree, to focus.
    pub fn list(&self) -> Option<WidgetId> {
        self.view.get()
    }
}

/// `n result(s)`.
fn results(n: usize) -> String {
    format!("{n} {}", if n == 1 { "result" } else { "results" })
}

/// A tab's tree from its usages (sorted by file, then position).
#[allow(clippy::too_many_arguments)]
fn build(
    kind: Kind,
    name: &str,
    usages: &[Usage],
    root: &Path,
    text_of: &dyn Fn(&Path) -> Option<String>,
    styler: Option<&CodeStyler>,
    file_icon: Option<&FileIconFor>,
) -> Tab {
    let mut tab = Tab {
        refactor: None,
        rerun: None,
        title: match kind {
            Kind::Usages => format!("Usages of '{name}'"),
            Kind::Occurrences => format!("Occurrences of '{name}'"),
        },
        tree: empty_tree(),
        usages: vec![None],
        icons: vec![None],
        iconless: vec![true],
        spans: vec![None],
        files: vec![None],
        excluded: Vec::new(),
    };
    let plain = SpanStyle {
        color: theme::UI_TEXT.get(),
        ..SpanStyle::default()
    };
    let muted = SpanStyle {
        color: theme::UI_TEXT_SECONDARY.get(),
        ..SpanStyle::default()
    };
    // A node under `parent`: its label (and styles), icon, usage.
    let add = |tab: &mut Tab,
               parent: u32,
               label: String,
               spans: Option<Spans>,
               icon: Option<Icon>,
               usage: Option<Usage>| {
        let id = tab.tree.nodes.len() as u32;
        let depth = tab.tree.nodes[parent as usize].depth + 1;
        tab.tree.nodes.push(Node {
            name: label.into(),
            parent,
            children: Vec::new(),
            is_dir: usage.is_none(),
            depth,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        });
        tab.tree.nodes[parent as usize].children.push(id);
        tab.iconless.push(icon.is_none());
        tab.icons.push(icon);
        tab.spans.push(spans);
        tab.files.push(usage.as_ref().map(|u| u.path.clone()));
        tab.usages.push(usage);
        id
    };
    // A label and its count, muted.
    let counted = |label: &str, n: usize, bold: bool| {
        let text = format!("{label}  {}", results(n));
        let spans = vec![
            (0..label.len(), SpanStyle { bold, ..plain }),
            (label.len()..text.len(), muted),
        ];
        (text, Some(spans))
    };
    let targets = add(&mut tab, 0, "Targets".into(), None, None, None);
    let what = match kind {
        Kind::Usages => format!("Usages of '{name}' in Project"),
        Kind::Occurrences => format!("Occurrences of '{name}' in Project"),
    };
    add(
        &mut tab,
        targets,
        what,
        None,
        Some(oxide_ui::icons::general_search().clone()),
        None,
    );
    let n = usages.len();
    let found = match kind {
        Kind::Usages => "Usages in Project",
        Kind::Occurrences => "Found occurrences in Project",
    };
    let (label, spans) = counted(found, n, true);
    let found = add(&mut tab, 0, label, spans, None, None);
    let (label, spans) = counted("Unclassified", n, false);
    let unclassified = add(&mut tab, found, label, spans, None, None);
    let module_name = root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let (label, spans) = counted(&module_name, n, false);
    let module = add(
        &mut tab,
        unclassified,
        label,
        spans,
        Some(oxide_ui::icons::module().clone()),
        None,
    );
    // By folder (in order), then file.
    let rel = |u: &Usage| u.path.strip_prefix(root).unwrap_or(&u.path).to_path_buf();
    let dir_of = |u: &Usage| {
        rel(u)
            .parent()
            .map_or_else(String::new, |d| d.display().to_string())
    };
    let mut dirs: Vec<String> = usages.iter().map(dir_of).collect();
    dirs.sort();
    dirs.dedup();
    for dir in dirs {
        let in_dir: Vec<&Usage> = usages.iter().filter(|u| dir_of(u) == dir).collect();
        let parent = if dir.is_empty() {
            module
        } else {
            let (label, spans) = counted(&dir, in_dir.len(), false);
            add(
                &mut tab,
                module,
                label,
                spans,
                Some(oxide_ui::icons::folder().clone()),
                None,
            )
        };
        let mut files: Vec<&Path> = in_dir.iter().map(|u| u.path.as_path()).collect();
        files.dedup();
        let several = files.len() > 1;
        for file in files {
            let here: Vec<&Usage> = in_dir.iter().copied().filter(|u| u.path == file).collect();
            let fname = file
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            let under = if several {
                let (label, spans) = counted(&fname, here.len(), false);
                let icon = match file_icon {
                    Some(f) => f(&fname),
                    None => oxide_ui::icons::for_file(&fname).clone(),
                };
                let id = add(&mut tab, parent, label, spans, Some(icon), None);
                tab.files[id as usize] = Some(file.to_path_buf());
                id
            } else {
                parent
            };
            let text = text_of(file).unwrap_or_default();
            let ext = crate::language::file_ext(file);
            let ext = ext.as_deref().unwrap_or("");
            for u in here {
                let line = text.lines().nth(u.line as usize).unwrap_or("");
                let (code, hit) = trimmed(line, u.start, u.end);
                let num = format!("{}  ", u.line + 1);
                let colours = styler
                    .map(|f| f(ext, &code).into_iter().next().unwrap_or_default())
                    .unwrap_or_default();
                let mut spans = vec![(0..num.len(), muted)];
                spans.extend(
                    code_spans(&colours, &hit, code.len())
                        .into_iter()
                        .map(|(r, st)| (r.start + num.len()..r.end + num.len(), st)),
                );
                add(
                    &mut tab,
                    under,
                    format!("{num}{code}"),
                    Some(spans),
                    None,
                    Some(u.clone()),
                );
            }
        }
    }
    tab
}

/// A usage's code's styles: its syntax colours, and the usage itself in
/// bold and the plain text colour, the colours cut around it.
fn code_spans(colours: &Spans, hit: &Range<usize>, len: usize) -> Spans {
    let mut out: Spans = Vec::new();
    for (r, st) in colours {
        let r = r.start.min(len)..r.end.min(len);
        for part in [r.start..r.end.min(hit.start), r.start.max(hit.end)..r.end] {
            if part.start < part.end {
                out.push((part, *st));
            }
        }
    }
    if hit.start < hit.end {
        out.push((
            hit.clone(),
            SpanStyle {
                color: theme::UI_TEXT.get(),
                bold: true,
                ..SpanStyle::default()
            },
        ));
    }
    out.sort_by_key(|(r, _)| r.start);
    out
}

/// `line` without its indentation, and the usage's bytes in what's left
/// (from UTF-16 columns).
fn trimmed(line: &str, start: u32, end: u32) -> (String, Range<usize>) {
    let byte = |col: u32| {
        let mut n = 0;
        for (b, c) in line.char_indices() {
            if n >= col {
                return b;
            }
            n += c.len_utf16() as u32;
        }
        line.len()
    };
    let indent = line.len() - line.trim_start().len();
    let code = line.trim().to_string();
    let a = byte(start).saturating_sub(indent).min(code.len());
    let b = byte(end).saturating_sub(indent).clamp(a, code.len());
    (code, a..b)
}

/// The identifier around byte `at` of `line`, if any.
pub fn word_at(line: &str, at: usize) -> Option<String> {
    let is = |c: char| c.is_alphanumeric() || c == '_';
    let at = at.min(line.len());
    let start = line[..at]
        .char_indices()
        .rev()
        .take_while(|(_, c)| is(*c))
        .last()
        .map_or(at, |(i, _)| i);
    let end = line[at..]
        .char_indices()
        .find(|(_, c)| !is(*c))
        .map_or(line.len(), |(i, _)| at + i);
    (start < end).then(|| line[start..end].to_string())
}

/// A tab's labels' styles, its excluded rows struck through and muted.
fn shown_spans(tab: &Tab) -> Vec<Option<Spans>> {
    tab.spans
        .iter()
        .enumerate()
        .map(|(i, sp)| {
            if !tab.excluded.get(i).copied().unwrap_or(false) {
                return sp.clone();
            }
            let len = tab.tree.nodes.get(i).map_or(0, |n| n.name.len());
            let strike = SpanStyle {
                color: theme::TEXT_MUTED.get(),
                strikethrough: true,
                ..SpanStyle::default()
            };
            Some(vec![(0..len, strike)])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tree as IntelliJ's (D-232): Targets, then the occurrences by
    /// group, module and folder; a file level only where a folder has
    /// several files; each usage its line number and code, the usage
    /// bold.
    #[test]
    fn results_are_a_tree_by_folder() {
        let (code, hit) = trimmed("    let s = AppState::new();", 12, 20);
        assert_eq!(code, "let s = AppState::new();");
        assert_eq!(&code[hit], "AppState");
        assert_eq!(
            word_at("use crate::state::AppState;", 20).as_deref(),
            Some("AppState")
        );
        assert_eq!(word_at("a + b", 2), None);
        let u = |p: &str, line| Usage {
            path: PathBuf::from(p),
            line,
            start: 0,
            end: 1,
        };
        let text = |_: &Path| Some("x\ny\nz".to_string());
        let tab = build(
            Kind::Occurrences,
            "x",
            &[
                u("/r/src/a.rs", 0),
                u("/r/src/routes/b.rs", 2),
                u("/r/src/routes/c.rs", 1),
            ],
            Path::new("/r"),
            &text,
            None,
            None,
        );
        let shown: Vec<String> = (1..tab.tree.nodes.len())
            .map(|i| {
                let n = &tab.tree.nodes[i];
                format!("{}{}", "  ".repeat(n.depth as usize - 1), n.name)
            })
            .collect();
        assert_eq!(
            shown,
            [
                "Targets",
                "  Occurrences of 'x' in Project",
                "Found occurrences in Project  3 results",
                "  Unclassified  3 results",
                "    r  3 results",
                "      src  1 result",
                "        1  x",
                "      src/routes  2 results",
                "        b.rs  1 result",
                "          3  z",
                "        c.rs  1 result",
                "          2  y",
            ]
        );
        assert_eq!(tab.title, "Occurrences of 'x'");
        assert!(
            tab.iconless[1] && !tab.iconless[2],
            "Targets bare, the search with its icon"
        );
        // The usage: its number muted, the usage bold.
        let usage = shown.iter().position(|s| s.ends_with("1  x")).unwrap() + 1;
        let spans = tab.spans[usage].as_ref().unwrap();
        assert_eq!(spans[0].0, 0..3);
        assert!(spans.iter().any(|(r, st)| *r == (3..4) && st.bold));
        assert_eq!(tab.usages[usage], Some(u("/r/src/a.rs", 0)));
    }

    /// Rerun (D-236): greyed for a tab that can't run again; clicked, it
    /// hands the current tab's search to the workbench once.
    #[test]
    fn rerun_hands_the_tab_search_over() {
        let usages = Usages::default();
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let content = (usages.tool_window().content)(&mut tree, &WorkbenchHandle::default());
        tree.append(root, content);
        let text = |_: &Path| Some("x".to_string());
        let u = Usage {
            path: PathBuf::from("/r/a.rs"),
            line: 0,
            start: 0,
            end: 1,
        };
        usages.show(&mut tree, "x", vec![u], Path::new("/r"), &text);
        let enabled = |tree: &mut WidgetTree| {
            let bar = usages.toolbar.get().unwrap();
            tree.get_mut_quiet::<IconBar>(bar)
                .unwrap()
                .set_enabled(RERUN, true)
                .is_none()
        };
        assert!(!enabled(&mut tree), "nothing to rerun yet");
        let rerun = Rerun::Usages {
            name: "x".into(),
            path: PathBuf::from("/r/a.rs"),
            line: 0,
            col: 0,
        };
        usages.set_rerun(&mut tree, rerun);
        assert!(enabled(&mut tree));
        usages.tools.borrow_mut().push(RERUN);
        usages.sync(&mut tree);
        assert!(matches!(usages.take_rerun(), Some(Rerun::Usages { name, .. }) if name == "x"));
        assert!(usages.take_rerun().is_none(), "once");
    }

    /// The usage's syntax colours are cut around it.
    #[test]
    fn code_colours_are_cut_around_the_usage() {
        let red = SpanStyle {
            color: oxide_render::Color::hex(0xff0000),
            ..SpanStyle::default()
        };
        let out = code_spans(&vec![(0..10, red)], &(4..7), 10);
        let ranges: Vec<_> = out.iter().map(|(r, st)| (r.clone(), st.bold)).collect();
        assert_eq!(ranges, [(0..4, false), (4..7, true), (7..10, false)]);
    }

    /// Results replace the current tab, or open one of their own; tabs
    /// switch and close (D-199).
    #[test]
    fn results_go_in_tabs() {
        let u = |line| Usage {
            path: PathBuf::from("/r/a.rs"),
            line,
            start: 0,
            end: 1,
        };
        let usages = Usages::default();
        let mut tree = WidgetTree::new();
        let text = |_: &Path| Some("x\ny".to_string());
        let show = |tree: &mut WidgetTree, name: &str, new_tab| {
            usages.show_titled(
                tree,
                Kind::Occurrences,
                name,
                vec![u(0)],
                Path::new("/r"),
                &text,
                new_tab,
            );
        };
        assert!(!usages.has_tabs());
        show(&mut tree, "a", false);
        show(&mut tree, "b", false);
        assert_eq!(usages.tab_count(), 1, "replaced");
        show(&mut tree, "c", true);
        assert_eq!(usages.tab_count(), 2);
        let title = |i: usize| usages.tabs.borrow().tabs[i].title.clone();
        assert_eq!(
            (title(0), title(1)),
            ("Occurrences of 'b'".into(), "Occurrences of 'c'".into())
        );
        assert_eq!(usages.tabs.borrow().current, 1);
        usages.requests.borrow_mut().push(TabRequest::Select(0));
        usages.sync(&mut tree);
        assert_eq!(usages.tabs.borrow().current, 0);
        usages.requests.borrow_mut().push(TabRequest::Close(0));
        usages.sync(&mut tree);
        assert_eq!(
            (usages.tab_count(), title(0)),
            (1, "Occurrences of 'c'".into())
        );
        usages.requests.borrow_mut().push(TabRequest::Close(0));
        usages.sync(&mut tree);
        assert!(!usages.has_tabs());
    }
}
