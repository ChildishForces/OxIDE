//! The Services tool window (D-896), IntelliJ's (⌘8): what tooling runs
//! or connects to, as a tree on the left, the selected node's details as
//! tabs on the right. The platform names no service: tooling contributes
//! [`ServiceProvider`]s (a profile's `Contributions::services`), each a
//! root of the tree with its own nodes, actions and details.
//!
//! - **Nodes** come from the provider whenever they change
//!   ([`ServiceProvider::nodes`]); the tree keeps what's open and selected
//!   by each node's key.
//! - **Actions** are the selected node's ([`ServiceProvider::actions`]):
//!   those marked `toolbar` sit on the window's toolbar, all of them in its
//!   right-click menu; the `default` one runs on a double-click or Enter.
//! - **Details** are tabs ([`ServiceTab`]): a live log (a console the
//!   provider writes to), text, or a table of properties.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::Icon;
use oxide_ui::Waker;
use oxide_ui::kit::taffy::{
    Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{
    Axis, Button, ContextMenu, IconBar, Label, MenuEntry, MenuRow, Panel, Prose, ScrollView,
    SharedModel, Side, SplitOptions, TabBar, TabItem, TableModel, TableView,
};
use oxide_ui::kit::{OverlayOptions, Placement, WidgetId, WidgetTree};
use oxide_ui::theme::{self, Paint};
use oxide_ui::tree::{FileTree, Node, TreeView};

use crate::console::{ConsoleDoc, ConsoleStyles};
use crate::settings::Settings;
use crate::{Anchor, ToolWindow};

/// A node of a provider's tree.
#[derive(Clone, Debug, Default)]
pub struct ServiceNode {
    /// Stable across refreshes and unique within its provider: what keeps
    /// it open and selected, and what actions are asked for.
    pub key: String,
    pub label: String,
    /// Grey text after the label (a container's status, an image's size).
    pub detail: Option<String>,
    /// The detail's colour, if not grey (running green).
    pub detail_color: Option<Paint>,
    pub icon: Option<Icon>,
    pub children: Vec<ServiceNode>,
}

/// Something a node offers.
#[derive(Clone, Debug)]
pub struct ServiceAction {
    pub id: String,
    pub title: String,
    pub icon: Option<Icon>,
    pub enabled: bool,
    /// On the window's toolbar while the node is selected (needs an icon).
    pub toolbar: bool,
    /// A line before it in the menu.
    pub separator: bool,
    /// Run by a double-click or Enter.
    pub default: bool,
}

impl ServiceAction {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            icon: None,
            enabled: true,
            toolbar: false,
            separator: false,
            default: false,
        }
    }

    pub fn icon(mut self, icon: &Icon) -> Self {
        self.icon = Some(icon.clone());
        self
    }

    pub fn toolbar(mut self) -> Self {
        self.toolbar = true;
        self
    }

    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }

    pub fn separator(mut self) -> Self {
        self.separator = true;
        self
    }

    pub fn default_action(mut self) -> Self {
        self.default = true;
        self
    }
}

/// A tab of a node's details.
#[derive(Clone)]
pub enum ServiceTab {
    /// A console the provider writes to as output comes (a log).
    Log {
        title: String,
        doc: Rc<RefCell<ConsoleDoc>>,
    },
    /// Text, fixed until the details are asked for again.
    Text { title: String, text: String },
    /// A message in place of content (a connection that failed): a
    /// heading, text that wraps (a paragraph per blank line), buttons
    /// that perform the node's actions (`(action id, title)`; the first is
    /// the default), then `detail` as it is, in the monospace font (the
    /// error).
    Message {
        title: String,
        heading: String,
        text: String,
        buttons: Vec<(String, String)>,
        detail: String,
    },
    /// Rows under column headers (properties: two columns).
    Table {
        title: String,
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
    },
}

impl ServiceTab {
    pub fn title(&self) -> &str {
        match self {
            Self::Log { title, .. }
            | Self::Text { title, .. }
            | Self::Message { title, .. }
            | Self::Table { title, .. } => title,
        }
    }
}

/// What a provider asks of the workbench.
#[derive(Clone, Debug, PartialEq)]
pub enum ServiceRequest {
    /// A Terminal tab running `argv` (a shell inside something), titled.
    Terminal { title: String, argv: Vec<String> },
    /// A file opened in an editor.
    Open(PathBuf),
    /// A line in the status bar (an error, what was done).
    Notice(String),
    /// Text put on the clipboard.
    Copy(String),
    /// Settings opened at a page.
    Settings(String),
}

/// One root of the Services tree, from a profile (D-896).
pub trait ServiceProvider {
    /// Start, on the first frame it's active: the waker wakes the UI
    /// thread when there's something to take (`nodes`, `details_changed`,
    /// `take_requests`).
    fn start(&mut self, waker: Waker);
    /// The settings, at start and whenever they change.
    fn settings_changed(&mut self, settings: &Settings) {
        let _ = settings;
    }
    /// Its nodes (the first is its root), when they changed since the
    /// last call.
    fn nodes(&mut self) -> Option<Vec<ServiceNode>>;
    /// What a node offers.
    fn actions(&self, key: &str) -> Vec<ServiceAction>;
    /// Do one (UI thread: it may open a dialog).
    fn perform(&mut self, tree: &mut WidgetTree, key: &str, action: &str);
    /// A node's details, asked when it's selected.
    fn details(&mut self, key: &str) -> Vec<ServiceTab>;
    /// A table tab's row chosen (a double-click or Enter, D-897): a file
    /// in a list to open, a folder to go into.
    fn row_chosen(&mut self, tree: &mut WidgetTree, key: &str, tab: &str, row: usize) {
        let _ = (tree, key, tab, row);
    }
    /// The selected node's details changed (a property read): ask again.
    fn details_changed(&mut self) -> bool {
        false
    }
    /// Each frame (UI thread): dialogs it opened, answered.
    fn poll(&mut self, tree: &mut WidgetTree) {
        let _ = tree;
    }
    fn take_requests(&mut self) -> Vec<ServiceRequest> {
        Vec::new()
    }
    /// Parked (its profile switched off): stop watching.
    fn stop(&mut self) {}
}

/// The toggle action.
pub fn action() -> oxide_ui::kit::Action {
    oxide_ui::kit::Action::new("toolwindow.services")
}

/// A table nobody edits.
struct ReadOnly {
    columns: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl TableModel for ReadOnly {
    fn rows(&self) -> usize {
        self.rows.len()
    }
    fn columns(&self) -> usize {
        self.columns.len()
    }
    fn header(&self, column: usize) -> String {
        self.columns.get(column).cloned().unwrap_or_default()
    }
    fn cell(&self, row: usize, column: usize) -> String {
        self.rows
            .get(row)
            .and_then(|r| r.get(column))
            .cloned()
            .unwrap_or_default()
    }
    fn editable(&self) -> bool {
        false
    }
    fn set_cell(&mut self, _: usize, _: usize, _: &str) {}
    fn insert_rows(&mut self, _: usize, _: usize) {}
    fn remove_rows(&mut self, _: &[usize]) {}
    fn insert_column(&mut self, _: usize, _: &str) {}
    fn remove_column(&mut self, _: usize) {}
    fn version(&self) -> u64 {
        1
    }
}

/// The window's widgets, once built, and what they report.
#[derive(Default)]
struct Ui {
    tree: Cell<Option<WidgetId>>,
    toolbar: Cell<Option<WidgetId>>,
    tabs: Cell<Option<WidgetId>>,
    /// The tabs' row (hidden when there are none).
    tabs_row: Cell<Option<WidgetId>>,
    body: Cell<Option<WidgetId>>,
    empty: Cell<Option<WidgetId>>,
    /// A node chosen (by input), opened (double-click or Enter), and a
    /// right-click (node, where).
    selected: Cell<Option<u32>>,
    opened: RefCell<Vec<u32>>,
    menu_at: Cell<Option<(u32, (f32, f32))>>,
    toolbar_clicked: RefCell<Vec<usize>>,
    tab_clicked: Cell<Option<usize>>,
    /// A message's button clicked: its action.
    message_clicked: RefCell<Option<String>>,
    /// A table's row chosen.
    row_chosen: Cell<Option<usize>>,
    /// What the tree says when it's empty.
    empty_text: RefCell<String>,
}

/// A tab shown: its widget, and the console it follows (a log).
struct Shown {
    widget: WidgetId,
    doc: Option<Rc<RefCell<ConsoleDoc>>>,
}

/// A node's menu, open: the overlay, its choice, the provider and node,
/// and each row's action.
struct OpenMenu {
    overlay: WidgetId,
    chosen: Rc<Cell<Option<usize>>>,
    provider: usize,
    key: String,
    ids: Vec<String>,
}

/// The tree's columns, as they're built.
struct Flat {
    nodes: Vec<Node>,
    keys: Vec<Option<(usize, String)>>,
    icons: Vec<Option<Icon>>,
    details: Vec<Option<Vec<String>>>,
    colors: Vec<Option<Paint>>,
}

/// The Services window and its providers (the workbench owns it).
pub struct Services {
    ui: Rc<Ui>,
    /// The providers, with the profile each came from.
    pub providers: Vec<(Box<dyn ServiceProvider>, &'static str)>,
    /// Each provider's last nodes.
    roots: Vec<Vec<ServiceNode>>,
    /// The tree's nodes: (provider, key) by node index.
    keys: Vec<Option<(usize, String)>>,
    /// The selection, by provider and key.
    selected: Option<(usize, String)>,
    /// What's open, by provider and key (kept across refreshes).
    open: std::collections::HashSet<(usize, String)>,
    /// Nodes shown before: one new near the top (a provider's root, its
    /// groups) opens the first time it has children.
    seen: std::collections::HashSet<(usize, String)>,
    tabs: Vec<ServiceTab>,
    tab: usize,
    shown: Vec<Shown>,
    toolbar: Vec<ServiceAction>,
    menu: Option<OpenMenu>,
    started: bool,
    dirty: bool,
}

impl Default for Services {
    fn default() -> Self {
        Self::new()
    }
}

fn fill(dir: FlexDirection) -> Style {
    Style {
        flex_direction: dir,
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

fn node(name: &str, parent: u32, depth: u16, is_dir: bool) -> Node {
    Node {
        name: name.into(),
        parent,
        children: Vec::new(),
        is_dir,
        depth,
        kind: None,
        unloaded: false,
        member: None,
        nested: false,
    }
}

impl Services {
    pub fn new() -> Self {
        Self::with_empty_text("No services: tools you install that OxIDE works with show here")
    }

    /// A window of its own kind (Language Services, D-1120), saying
    /// `empty` while it has nothing.
    pub fn with_empty_text(empty: &str) -> Self {
        let ui = Rc::new(Ui::default());
        *ui.empty_text.borrow_mut() = empty.to_string();
        Self {
            ui,
            providers: Vec::new(),
            roots: Vec::new(),
            keys: Vec::new(),
            selected: None,
            open: Default::default(),
            seen: Default::default(),
            tabs: Vec::new(),
            tab: 0,
            shown: Vec::new(),
            toolbar: Vec::new(),
            menu: None,
            started: false,
            dirty: true,
        }
    }

    /// The tool window (bottom, ⌘8).
    pub fn tool_window(&self) -> ToolWindow {
        let ui = self.ui.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: "services".into(),
            title: "Services".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_services().clone()),
            stripe_label: "Sv".into(),
            keys: Some("cmd+8".into()),
            open: false,
            title_widget: None,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, _| content(tree, &ui)),
        }
    }

    /// The tool window as another kind (D-1120): its id, title, icon,
    /// stripe label and where it docks; no keys.
    pub fn tool_window_as(
        &self,
        id: &str,
        title: &str,
        icon: &oxide_render::Icon,
        stripe_label: &str,
        anchor: Anchor,
    ) -> ToolWindow {
        let mut w = self.tool_window();
        w.id = id.into();
        w.title = title.into();
        w.icon = Some(icon.clone());
        w.stripe_label = stripe_label.into();
        w.anchor = anchor;
        w.keys = None;
        w
    }

    /// Select provider `p`'s node `key`, as a click does (D-1120: a
    /// server's log shown from the status bar).
    pub fn select(&mut self, tree: &mut WidgetTree, p: usize, key: &str) {
        let sel = (p, key.to_string());
        if let Some(list) = self.ui.tree.get()
            && let Some(n) = self.keys.iter().position(|k| k.as_ref() == Some(&sel))
            && let Some(v) = tree.get_mut::<TreeView>(list)
        {
            v.select_node(n as u32);
        }
        if self.selected.as_ref() != Some(&sel) {
            self.selected = Some(sel);
            self.load_details(tree);
        }
    }

    /// Whether any provider is active (the window's stripe button shows).
    pub fn any(&self) -> bool {
        !self.providers.is_empty()
    }

    /// Add providers from a profile (started at once if the window's
    /// started).
    pub fn add(
        &mut self,
        providers: Vec<Box<dyn ServiceProvider>>,
        owner: &'static str,
        waker: Option<&Waker>,
        settings: &Settings,
    ) {
        for mut p in providers {
            // Started now if the window has; else with the others.
            if self.started
                && let Some(w) = waker
            {
                p.settings_changed(settings);
                p.start(w.clone());
            }
            self.providers.push((p, owner));
            self.roots.push(Vec::new());
        }
        self.dirty = true;
    }

    /// Take out a profile's providers (parked while it's inactive).
    pub fn remove(&mut self, owner: &str) -> Vec<Box<dyn ServiceProvider>> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.providers.len() {
            if self.providers[i].1 == owner {
                let (mut p, _) = self.providers.remove(i);
                p.stop();
                self.roots.remove(i);
                out.push(p);
            } else {
                i += 1;
            }
        }
        if !out.is_empty() {
            self.selected = None;
            self.open.clear();
            self.dirty = true;
        }
        out
    }

    /// The settings changed (and once at start).
    pub fn settings_changed(&mut self, settings: &Settings) {
        for (p, _) in &mut self.providers {
            p.settings_changed(settings);
        }
    }

    /// Each frame: start, take new nodes and details, answer the window's
    /// clicks. Returns what the providers asked of the workbench.
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        waker: Option<&Waker>,
        settings: &Settings,
    ) -> Vec<ServiceRequest> {
        if !self.started
            && let Some(w) = waker
        {
            self.started = true;
            for (p, _) in &mut self.providers {
                p.settings_changed(settings);
                p.start(w.clone());
            }
        }
        let mut out = Vec::new();
        for (i, (p, _)) in self.providers.iter_mut().enumerate() {
            p.poll(tree);
            if let Some(nodes) = p.nodes() {
                self.roots[i] = nodes;
                self.dirty = true;
            }
            out.extend(p.take_requests());
        }
        if self.dirty {
            self.dirty = false;
            self.rebuild(tree);
        }
        // The selection, from input.
        if let Some(n) = self.ui.selected.take() {
            let key = self.keys.get(n as usize).cloned().flatten();
            if key != self.selected {
                self.selected = key;
                self.load_details(tree);
            }
        }
        if let Some(sel) = self.selected.clone()
            && let Some((p, _)) = self.providers.get_mut(sel.0)
            && p.details_changed()
        {
            self.load_details(tree);
        }
        // The default action, on a double-click or Enter.
        let opened: Vec<u32> = self.ui.opened.borrow_mut().drain(..).collect();
        for n in opened {
            if let Some(Some((p, key))) = self.keys.get(n as usize).cloned()
                && let Some(a) = self.providers[p]
                    .0
                    .actions(&key)
                    .into_iter()
                    .find(|a| a.default && a.enabled)
            {
                self.providers[p].0.perform(tree, &key, &a.id);
            }
        }
        // The toolbar.
        let clicks: Vec<usize> = self.ui.toolbar_clicked.borrow_mut().drain(..).collect();
        for i in clicks {
            if let (Some(a), Some((p, key))) = (self.toolbar.get(i).cloned(), self.selected.clone())
                && a.enabled
            {
                self.providers[p].0.perform(tree, &key, &a.id);
            }
        }
        // A message's button: the node's action.
        let clicked = self.ui.message_clicked.borrow_mut().take();
        if let (Some(id), Some((p, key))) = (clicked, self.selected.clone()) {
            self.providers[p].0.perform(tree, &key, &id);
        }
        // A right-click: the node's menu.
        if let Some((n, at)) = self.ui.menu_at.take()
            && let Some(Some((p, key))) = self.keys.get(n as usize).cloned()
        {
            self.show_menu(tree, p, key, at);
        }
        self.poll_menu(tree);
        // A tab chosen.
        if let Some(t) = self.ui.tab_clicked.take()
            && t != self.tab
        {
            self.tab = t;
            if let Some(bar) = self.ui.tabs.get()
                && let Some(b) = tree.get_mut::<TabBar>(bar)
            {
                for r in b.set_selected(Some(t)) {
                    tree.invalidate(r);
                }
            }
            self.show_tab(tree);
        }
        // A table's row chosen.
        if let Some(row) = self.ui.row_chosen.take()
            && let Some((p, key)) = self.selected.clone()
            && let Some(tab) = self.tabs.get(self.tab).map(|t| t.title().to_string())
        {
            self.providers[p].0.row_chosen(tree, &key, &tab, row);
        }
        // Logs follow their consoles.
        for s in &self.shown {
            if let Some(doc) = &s.doc {
                crate::run::show_changes(tree, s.widget, doc);
            }
        }
        out
    }

    /// The tree again from the providers' nodes, keeping what's open and
    /// selected.
    fn rebuild(&mut self, tree: &mut WidgetTree) {
        let Some(list) = self.ui.tree.get() else {
            return;
        };
        // What's open now, by key.
        if let Some(v) = tree.get_mut_quiet::<TreeView>(list) {
            for row in 0..v.row_count() {
                let n = v.node_at(row) as usize;
                if let Some(Some(k)) = self.keys.get(n) {
                    if v.is_expanded(row) {
                        self.open.insert(k.clone());
                    } else {
                        self.open.remove(k);
                    }
                }
            }
        }
        fn walk(p: usize, n: &ServiceNode, parent: u32, depth: u16, out: &mut Flat) {
            let id = out.nodes.len() as u32;
            // (Providers keep labels apart among siblings: the tree keys
            // rows by their path of labels.)
            out.nodes
                .push(node(&n.label, parent, depth, !n.children.is_empty()));
            out.nodes[parent as usize].children.push(id);
            out.keys.push(Some((p, n.key.clone())));
            out.icons.push(n.icon.clone());
            out.details.push(n.detail.clone().map(|d| vec![d]));
            out.colors.push(n.detail_color);
            for c in &n.children {
                walk(p, c, id, depth + 1, out);
            }
        }
        let mut out = Flat {
            nodes: vec![node("", 0, 0, true)],
            keys: vec![None],
            icons: vec![None],
            details: vec![None],
            colors: vec![None],
        };
        for (p, roots) in self.roots.iter().enumerate() {
            for r in roots {
                walk(p, r, 0, 1, &mut out);
            }
        }
        let Flat {
            nodes,
            keys,
            icons,
            details,
            colors,
        } = out;
        let depths: Vec<u16> = nodes.iter().map(|n| n.depth).collect();
        let parents: Vec<bool> = nodes.iter().map(|n| !n.children.is_empty()).collect();
        let empty = nodes.len() == 1;
        if let Some(e) = self.ui.empty.get() {
            tree.set_hidden(e, !empty);
        }
        tree.set_hidden(list, empty);
        if let Some(v) = tree.get_mut::<TreeView>(list) {
            v.set_tree(FileTree {
                root: PathBuf::new(),
                nodes,
                mounts: Vec::new(),
            });
            v.set_node_icons(icons);
            v.set_node_details(details);
            v.set_node_detail_colors(
                colors
                    .into_iter()
                    .map(|c| c.map(|c| vec![Some(c)]))
                    .collect(),
            );
            // Open what was open; a provider's root and its groups, the
            // first time they have children. (Rows below an opened one
            // appear as it opens: go on until nothing more opens.)
            let mut opened = true;
            while opened {
                opened = false;
                for row in (0..v.row_count()).rev() {
                    let n = v.node_at(row) as usize;
                    let Some(Some(k)) = keys.get(n) else { continue };
                    if v.is_expanded(row) {
                        continue;
                    }
                    let depth = depths.get(n).copied().unwrap_or(0);
                    let parent = parents.get(n).copied().unwrap_or(false);
                    let new = parent && depth <= 2 && !self.seen.contains(k);
                    if parent && (self.open.contains(k) || new) {
                        v.set_expanded(row, true);
                        if new {
                            self.open.insert(k.clone());
                        }
                        opened = true;
                    }
                }
            }
            for (k, &p) in keys.iter().zip(&parents) {
                if let (Some(k), true) = (k, p) {
                    self.seen.insert(k.clone());
                }
            }
            if let Some(sel) = &self.selected
                && let Some(n) = keys.iter().position(|k| k.as_ref() == Some(sel))
            {
                v.select_node(n as u32);
            }
        }
        self.keys = keys;
        // Nothing chosen yet: the first provider's root, as the tree
        // highlights it.
        if self.selected.is_none()
            && let Some(first) = self.keys.iter().flatten().next().cloned()
        {
            self.selected = Some(first.clone());
            if let Some(v) = tree.get_mut::<TreeView>(list)
                && let Some(n) = self.keys.iter().position(|k| k.as_ref() == Some(&first))
            {
                v.select_node(n as u32);
            }
            self.load_details(tree);
        }
        // A selection gone: its details too.
        if let Some(sel) = &self.selected
            && !self.keys.iter().any(|k| k.as_ref() == Some(sel))
        {
            self.selected = None;
            self.load_details(tree);
        } else {
            self.update_toolbar(tree);
        }
        tree.set_needs_layout();
    }

    /// The toolbar for the selected node.
    fn update_toolbar(&mut self, tree: &mut WidgetTree) {
        let actions: Vec<ServiceAction> = match &self.selected {
            Some((p, key)) => self.providers[*p]
                .0
                .actions(key)
                .into_iter()
                .filter(|a| a.toolbar && a.icon.is_some())
                .collect(),
            None => Vec::new(),
        };
        let same = actions.len() == self.toolbar.len()
            && actions
                .iter()
                .zip(&self.toolbar)
                .all(|(a, b)| a.id == b.id && a.enabled == b.enabled);
        if same {
            return;
        }
        self.toolbar = actions;
        let Some(bar) = self.ui.toolbar.get() else {
            return;
        };
        let items: Vec<(Icon, String)> = self
            .toolbar
            .iter()
            .filter_map(|a| Some((a.icon.clone()?, a.title.clone())))
            .collect();
        let enabled: Vec<bool> = self.toolbar.iter().map(|a| a.enabled).collect();
        // A new bar for the node's actions, in the old one's place.
        let Some(parent) = tree.parent(bar) else {
            return;
        };
        tree.remove(bar);
        let u = self.ui.clone();
        let mut b =
            IconBar::new(items).on_click(move |_, i| u.toolbar_clicked.borrow_mut().push(i));
        for (i, on) in enabled.into_iter().enumerate() {
            b.set_enabled(i, on);
        }
        let bar = tree.add_child(parent, b);
        self.ui.toolbar.set(Some(bar));
        tree.set_needs_layout();
    }

    /// Ask the selected node's details, and show them.
    fn load_details(&mut self, tree: &mut WidgetTree) {
        self.tabs = match &self.selected {
            Some((p, key)) => self.providers[*p].0.details(key),
            None => Vec::new(),
        };
        self.tab = self.tab.min(self.tabs.len().saturating_sub(1));
        if let Some(bar) = self.ui.tabs.get() {
            let items: Vec<TabItem> = self
                .tabs
                .iter()
                .map(|t| TabItem {
                    title: t.title().to_string(),
                    fixed: true,
                    ..Default::default()
                })
                .collect();
            let sel = (!items.is_empty()).then_some(self.tab);
            if let Some(b) = tree.get_mut::<TabBar>(bar) {
                let r = b.set_tabs(items, sel);
                tree.invalidate(r);
            }
            if let Some(row) = self.ui.tabs_row.get() {
                tree.set_hidden(row, self.tabs.is_empty());
            }
        }
        self.update_toolbar(tree);
        self.show_tab(tree);
    }

    /// The chosen tab's content in the body.
    fn show_tab(&mut self, tree: &mut WidgetTree) {
        let Some(body) = self.ui.body.get() else {
            return;
        };
        for s in self.shown.drain(..) {
            tree.remove(s.widget);
        }
        let Some(tab) = self.tabs.get(self.tab).cloned() else {
            tree.set_needs_layout();
            return;
        };
        let shown = match tab {
            ServiceTab::Log { doc, .. } => {
                // The whole console now, then its changes as they come.
                doc.borrow_mut().mark_all_changed();
                let styles = Rc::new(ConsoleStyles::new(doc.clone(), PathBuf::new()));
                let editor = crate::run::console_editor(tree, body, styles);
                crate::run::show_changes(tree, editor, &doc);
                crate::run::scroll_to_end(tree, editor);
                Shown {
                    widget: editor,
                    doc: Some(doc),
                }
            }
            ServiceTab::Text { text, .. } => {
                let doc: Rc<RefCell<ConsoleDoc>> = Rc::default();
                doc.borrow_mut().write(&text, crate::console::Kind::Out);
                let styles = Rc::new(ConsoleStyles::new(doc.clone(), PathBuf::new()));
                let editor = crate::run::console_editor(tree, body, styles);
                crate::run::show_changes(tree, editor, &doc);
                Shown {
                    widget: editor,
                    doc: None,
                }
            }
            ServiceTab::Message {
                heading,
                text,
                buttons,
                detail,
                ..
            } => Shown {
                widget: message(tree, body, &self.ui, &heading, &text, &buttons, &detail),
                doc: None,
            },
            ServiceTab::Table { columns, rows, .. } => {
                let model: SharedModel = Rc::new(RefCell::new(ReadOnly { columns, rows }));
                let u = self.ui.clone();
                let table = tree.add_child(
                    body,
                    TableView::new(model).on_activate(move |_, row| u.row_chosen.set(Some(row))),
                );
                Shown {
                    widget: table,
                    doc: None,
                }
            }
        };
        self.shown.push(shown);
        tree.set_needs_layout();
    }

    fn show_menu(&mut self, tree: &mut WidgetTree, p: usize, key: String, at: (f32, f32)) {
        let actions = self.providers[p].0.actions(&key);
        if actions.is_empty() {
            return;
        }
        let mut entries: Vec<MenuEntry> = Vec::new();
        let mut ids = Vec::new();
        for a in &actions {
            if a.separator && !entries.is_empty() {
                entries.push(MenuEntry::Separator);
            }
            let mut row = MenuRow::new(a.title.clone(), ids.len()).enabled(a.enabled);
            if let Some(i) = &a.icon {
                row = row.icon(i);
            }
            entries.push(row.into());
            ids.push(a.id.clone());
        }
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = tree.show_overlay(
            ContextMenu::new(entries, chosen.clone()),
            oxide_render::Rect::new(at.0, at.1, 1.0, 1.0),
            OverlayOptions {
                placement: Placement::At,
                gap: 0.0,
                takes_keys_first: true,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        self.menu = Some(OpenMenu {
            overlay: menu,
            chosen,
            provider: p,
            key,
            ids,
        });
    }

    fn poll_menu(&mut self, tree: &mut WidgetTree) {
        let Some(m) = self.menu.take() else {
            return;
        };
        let Some(i) = m.chosen.get() else {
            if tree.is_overlay(m.overlay) {
                self.menu = Some(m);
            }
            return;
        };
        tree.close_overlay(m.overlay);
        if let Some(id) = m.ids.get(i)
            && let Some((prov, _)) = self.providers.get_mut(m.provider)
        {
            prov.perform(tree, &m.key, id);
        }
    }

    /// The tabs' titles (tests).
    #[cfg(test)]
    pub fn tab_titles(&self) -> Vec<String> {
        self.tabs.iter().map(|t| t.title().to_string()).collect()
    }

    /// Select a node by provider and key, as a click does (tests).
    #[cfg(test)]
    pub fn select_for_tests(&mut self, tree: &mut WidgetTree, p: usize, key: &str) {
        self.selected = Some((p, key.to_string()));
        self.load_details(tree);
    }

    /// The tree's labels, depth-first (tests).
    #[cfg(test)]
    pub fn labels_for_tests(&self) -> Vec<String> {
        fn walk(n: &ServiceNode, out: &mut Vec<String>) {
            out.push(n.label.clone());
            for c in &n.children {
                walk(c, out);
            }
        }
        let mut out = Vec::new();
        for r in self.roots.iter().flatten() {
            walk(r, &mut out);
        }
        out
    }

    /// The toolbar's actions' ids (tests).
    #[cfg(test)]
    pub fn toolbar_for_tests(&self) -> Vec<String> {
        self.toolbar.iter().map(|a| a.id.clone()).collect()
    }
}

/// The window: the toolbar over the tree on the left, the details' tabs
/// over their content on the right.
fn content(tree: &mut WidgetTree, ui: &Rc<Ui>) -> WidgetId {
    // A hairline under the header, as the other bottom windows'; the
    // panes under it.
    let column = tree.add(Panel::new(fill(FlexDirection::Column)));
    crate::build::hairline(tree, column, false);
    let row = tree.add_child(column, Panel::new(fill(FlexDirection::Row)));
    let left = tree.add(Panel::new(fill(FlexDirection::Column)));
    let pad = |v: f32| LengthPercentage::length(v);
    let bar_box = tree.add_child(
        left,
        Panel::new(Style {
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(6.0),
                right: pad(6.0),
                top: pad(2.0),
                bottom: pad(2.0),
            },
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(26.0),
            },
            ..Default::default()
        }),
    );
    let u = ui.clone();
    let bar = tree.add_child(
        bar_box,
        IconBar::new(Vec::new()).on_click(move |_, i| u.toolbar_clicked.borrow_mut().push(i)),
    );
    ui.toolbar.set(Some(bar));
    let empty = tree.add_child(
        left,
        Label::new(ui.empty_text.borrow().clone())
            .color(theme::TEXT_MUTED)
            .with_style(Style {
                margin: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::length(12.0),
                    right: LengthPercentageAuto::length(8.0),
                    top: LengthPercentageAuto::length(6.0),
                    bottom: LengthPercentageAuto::length(4.0),
                },
                ..Default::default()
            }),
    );
    ui.empty.set(Some(empty));
    let (s, o, m) = (ui.clone(), ui.clone(), ui.clone());
    let mut view = TreeView::new(FileTree {
        root: PathBuf::new(),
        nodes: vec![node("", 0, 0, true)],
        mounts: Vec::new(),
    })
    .on_select(move |_, n| s.selected.set(Some(n)))
    .on_open_node(move |_, n| o.opened.borrow_mut().push(n))
    .on_menu_node(move |_, n, at| {
        m.selected.set(Some(n));
        m.menu_at.set(Some((n, at)));
    });
    view.set_hide_root(true);
    view.set_indent_guides(true);
    view.set_inset_top(3.0);
    view.set_inset_bottom(3.0);
    let list = tree.add_child(left, view);
    tree.set_hidden(list, true);
    ui.tree.set(Some(list));
    let right = tree.add(Panel::new(fill(FlexDirection::Column)));
    // The tabs in a row as tall as the toolbar's, beside it (an inline
    // bar is as tall as its row: alone in the column it took half).
    let tabs_row = tree.add_child(
        right,
        Panel::new(Style {
            flex_shrink: 0.0,
            flex_direction: FlexDirection::Row,
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(2.0),
                right: pad(6.0),
                top: pad(2.0),
                bottom: pad(2.0),
            },
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(26.0),
            },
            ..Default::default()
        }),
    );
    tree.set_hidden(tabs_row, true);
    ui.tabs_row.set(Some(tabs_row));
    let t = ui.clone();
    let tabs = tree.add_child(
        tabs_row,
        TabBar::new()
            .inline()
            .small()
            .on_select(move |_, i| t.tab_clicked.set(Some(i))),
    );
    ui.tabs.set(Some(tabs));
    let body = tree.add_child(right, Panel::new(fill(FlexDirection::Column)));
    ui.body.set(Some(body));
    oxide_ui::kit::widgets::split(
        tree,
        row,
        left,
        right,
        SplitOptions {
            min: 180.0,
            line: theme::SHELL.into(),
            grab: 10.0,
            ..SplitOptions::new(Axis::Horizontal, Side::Leading, 480.0)
        },
    );
    column
}

/// A message in `body`, from the top left and scrolling when the pane is
/// short: its heading, its text (a paragraph per blank line, wrapped to
/// the pane), its buttons and its detail.
fn message(
    tree: &mut WidgetTree,
    body: WidgetId,
    ui: &Rc<Ui>,
    heading: &str,
    text: &str,
    buttons: &[(String, String)],
    detail: &str,
) -> WidgetId {
    let pad = |v: f32| LengthPercentage::length(v);
    let scroll = tree.add_child(body, ScrollView::new());
    let column = tree.add_child(
        scroll,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            gap: oxide_ui::kit::taffy::Size {
                width: pad(0.0),
                height: pad(8.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(12.0),
                right: pad(12.0),
                top: pad(10.0),
                bottom: pad(10.0),
            },
            ..Default::default()
        }),
    );
    tree.add_child(column, Label::new(heading).bold());
    for para in text.split("\n\n").filter(|p| !p.trim().is_empty()) {
        tree.add_child(
            column,
            Prose::plain(para.trim())
                .color(theme::TEXT_MUTED)
                .max_width(720.0),
        );
    }
    if !buttons.is_empty() {
        let row = tree.add_child(
            column,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                gap: oxide_ui::kit::taffy::Size {
                    width: pad(8.0),
                    height: pad(0.0),
                },
                margin: oxide_ui::kit::taffy::Rect {
                    left: LengthPercentageAuto::length(0.0),
                    right: LengthPercentageAuto::length(0.0),
                    top: LengthPercentageAuto::length(4.0),
                    bottom: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        for (i, (id, title)) in buttons.iter().enumerate() {
            let (u, id) = (ui.clone(), id.clone());
            let mut b = Button::new(title.clone())
                .on_click(move |_| *u.message_clicked.borrow_mut() = Some(id.clone()));
            if i == 0 {
                b = b.default_button();
            }
            tree.add_child(row, b);
        }
    }
    if !detail.trim().is_empty() {
        tree.add_child(
            column,
            Prose::plain(detail.trim())
                .mono()
                .size(12.0)
                .color(theme::TEXT_MUTED)
                .max_width(720.0),
        );
    }
    scroll
}

/// Keys of every node, for finding one (tests).
#[cfg(test)]
pub fn keys_of(nodes: &[ServiceNode]) -> std::collections::HashMap<String, String> {
    fn walk(n: &ServiceNode, out: &mut std::collections::HashMap<String, String>) {
        out.insert(n.key.clone(), n.label.clone());
        for c in &n.children {
            walk(c, out);
        }
    }
    let mut out = std::collections::HashMap::new();
    for n in nodes {
        walk(n, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A provider with a root, a group and two items; it records what's
    /// performed.
    struct Fake {
        nodes: Option<Vec<ServiceNode>>,
        done: Rc<RefCell<Vec<String>>>,
    }

    impl ServiceProvider for Fake {
        fn start(&mut self, _: Waker) {}
        fn nodes(&mut self) -> Option<Vec<ServiceNode>> {
            self.nodes.take()
        }
        fn actions(&self, key: &str) -> Vec<ServiceAction> {
            if key == "a" {
                vec![
                    ServiceAction::new("start", "Start")
                        .icon(oxide_ui::icons::run_run())
                        .toolbar()
                        .default_action(),
                    ServiceAction::new("copy", "Copy").separator(),
                ]
            } else {
                Vec::new()
            }
        }
        fn perform(&mut self, _: &mut WidgetTree, key: &str, action: &str) {
            self.done.borrow_mut().push(format!("{key}:{action}"));
        }
        fn row_chosen(&mut self, _: &mut WidgetTree, key: &str, tab: &str, row: usize) {
            self.done.borrow_mut().push(format!("{key}:{tab}:{row}"));
        }
        fn details(&mut self, key: &str) -> Vec<ServiceTab> {
            vec![
                ServiceTab::Text {
                    title: "Inspection".into(),
                    text: format!("about {key}"),
                },
                ServiceTab::Table {
                    title: "Labels".into(),
                    columns: vec!["Name".into(), "Value".into()],
                    rows: vec![vec!["a".into(), "1".into()]],
                },
                ServiceTab::Message {
                    title: "Connection".into(),
                    heading: "Can't connect".into(),
                    text: "Why.\n\nWhat to do.".into(),
                    buttons: vec![("retry".into(), "Try Again".into())],
                    detail: "the error".into(),
                },
            ]
        }
    }

    fn item(key: &str) -> ServiceNode {
        ServiceNode {
            key: key.into(),
            label: format!("item {key}"),
            icon: Some(oxide_ui::icons::run_run().clone()),
            ..Default::default()
        }
    }

    #[test]
    fn a_provider_fills_the_window() {
        let mut tree = WidgetTree::new();
        let mut services = Services::new();
        let root = content(&mut tree, &services.ui);
        tree.set_root(root);
        let done: Rc<RefCell<Vec<String>>> = Rc::default();
        let nodes = vec![ServiceNode {
            key: "root".into(),
            label: "Tool".into(),
            children: vec![ServiceNode {
                key: "group".into(),
                label: "Things".into(),
                children: vec![item("a"), item("b")],
                ..Default::default()
            }],
            ..Default::default()
        }];
        services.add(
            vec![Box::new(Fake {
                nodes: Some(nodes),
                done: done.clone(),
            })],
            "fake",
            None,
            &Settings::default(),
        );
        assert!(services.any());
        services.sync(&mut tree, None, &Settings::default());
        assert_eq!(
            services.labels_for_tests(),
            ["Tool", "Things", "item a", "item b"]
        );
        // The root and its group open by themselves, and the root is
        // selected: its details shown.
        let list = services.ui.tree.get().unwrap();
        assert_eq!(tree.get_mut::<TreeView>(list).unwrap().row_count(), 4);
        assert_eq!(
            services.tab_titles(),
            ["Inspection", "Labels", "Connection"]
        );
        // The tabs in their own row, as tall as the toolbar's; the
        // content under it takes the rest (not half each).
        tree.layout((900.0, 400.0), 1.0, &mut oxide_render::TextSystem::new());
        let (row, body) = (
            tree.frame(services.ui.tabs_row.get().unwrap()),
            tree.frame(services.ui.body.get().unwrap()),
        );
        assert_eq!(row.h, 26.0);
        assert_eq!(body.y, row.y + row.h);
        assert!(body.h > 300.0, "{body:?}");
        // A node's toolbar, and its default action on a double-click.
        services.select_for_tests(&mut tree, 0, "a");
        assert_eq!(services.toolbar_for_tests(), ["start"]);
        services.ui.toolbar_clicked.borrow_mut().push(0);
        let a = services
            .keys
            .iter()
            .position(|k| k.as_ref().is_some_and(|k| k.1 == "a"));
        services.ui.opened.borrow_mut().push(a.unwrap() as u32);
        services.sync(&mut tree, None, &Settings::default());
        assert_eq!(*done.borrow(), ["a:start", "a:start"]);
        // A tab chosen: the table shown.
        services.ui.tab_clicked.set(Some(1));
        services.sync(&mut tree, None, &Settings::default());
        assert!(
            tree.get_mut::<TableView>(services.shown[0].widget)
                .is_some()
        );
        // A row chosen in it: the provider told which.
        services.ui.row_chosen.set(Some(0));
        services.sync(&mut tree, None, &Settings::default());
        assert_eq!(done.borrow().last().map(String::as_str), Some("a:Labels:0"));
        // A message: its button performs the node's action.
        services.ui.tab_clicked.set(Some(2));
        services.sync(&mut tree, None, &Settings::default());
        assert!(
            tree.get_mut::<ScrollView>(services.shown[0].widget)
                .is_some()
        );
        *services.ui.message_clicked.borrow_mut() = Some("retry".into());
        services.sync(&mut tree, None, &Settings::default());
        assert_eq!(done.borrow().last().map(String::as_str), Some("a:retry"));
        // Its profile switched off: parked, the window empty.
        let parked = services.remove("fake");
        assert_eq!(parked.len(), 1);
        assert!(!services.any());
        services.sync(&mut tree, None, &Settings::default());
        assert!(tree.is_hidden(list));
    }
}
