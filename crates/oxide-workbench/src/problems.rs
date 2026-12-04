//! The Problems tool window (⌘6, D-104, D-309, D-445), as RustRover's: tabs
//! in the header, **File** (the active file's problems) and **Project
//! Errors** (the errors of every file a check reported on, and open files'
//! own); a toolbar down the left (View Options: which severities and
//! grouping by them; Show Quick Fixes for the selected problem; Preview
//! Source); a small filter field over a tree of files, each with its
//! problems under it (an icon by severity, the message, where); and the
//! selected one's file in a preview at the right, when it's on. Errors
//! come first, then by line; files by path. Typing in the filter keeps the
//! problems whose message or file contains it, matches highlighted. Enter
//! or a double-click goes there.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_lsp::{Diagnostic, Severity};
use oxide_render::{Icon, SpanStyle};
use oxide_ui::kit::taffy::{
    Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{
    Axis, ContextMenu, IconBar, Label, MenuEntry, MenuRow, Panel, SearchField, Side, SplitOptions,
    TabBar, TabItem,
};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, NodeSpans, TreeView};

use crate::{Anchor, ToolWindow};

/// Files' icons, by name.
type IconFor = Rc<dyn Fn(&str) -> Icon>;

/// Matched characters: IntelliJ's search highlight's orange.
const MATCH: oxide_ui::theme::Token = oxide_ui::theme::MATCH_TEXT;

/// Problems by file (the Code Analysis tab's).
type FileProblems = Vec<(PathBuf, Vec<Diagnostic>)>;

/// Which problems show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    /// The active file's.
    #[default]
    File,
    /// Every file's errors (RustRover's Project Errors).
    Project,
    /// What a commit's Analyze code found (D-652), IntelliJ's Code
    /// Analysis: a tab of its own until closed.
    Analysis,
    /// What Inspect Code found (D-712), IntelliJ's Inspection Results:
    /// by inspection, a tab of its own until closed.
    Inspection,
    /// A profile's tab (S23: Rust's Rustfmt): what its check found, the
    /// check run when the tab is shown and after saves while it is.
    Contributed(usize),
}

/// Jump to Source (F4) from the list (S23).
pub const JUMP_TO_SOURCE: oxide_ui::kit::Action =
    oxide_ui::kit::Action::new("problems.jumpToSource");

/// A row of the problems' context menu (S23, IntelliJ's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuChoice {
    JumpToSource,
    QuickFixes,
    Copy,
    Describe,
}

/// The context menu's rows: what each does, its title and keys.
const MENU: [(MenuChoice, &str, &str); 4] = [
    (MenuChoice::JumpToSource, "Jump to Source", "F4"),
    (MenuChoice::QuickFixes, "Show Quick Fixes", "⌥⏎"),
    (MenuChoice::Copy, "Copy Problem Description", "⌘C"),
    (MenuChoice::Describe, "Show Problem Description", ""),
];

/// A problem Inspect Code found (D-712): its file, inspection (id, title,
/// group), severity's title, the problem, and whether it's excluded.
#[derive(Clone, Debug, PartialEq)]
pub struct InspectionItem {
    pub path: PathBuf,
    pub id: String,
    pub title: String,
    pub group: Vec<String>,
    pub level: String,
    pub diagnostic: Diagnostic,
    pub excluded: bool,
}

/// The toolbar's buttons (D-445).
const VIEW_OPTIONS: usize = 0;
const QUICK_FIX: usize = 1;
const PREVIEW: usize = 2;
/// Inspection Results' (D-712): Rerun, Exclude / Include, Export.
const RERUN: usize = 3;
const EXCLUDE: usize = 4;
const EXPORT: usize = 5;

/// View Options' rows.
const SHOW_ERRORS: usize = 0;
const SHOW_WARNINGS: usize = 1;
const GROUP: usize = 2;
/// Inspection Results' View Options (D-712).
const GROUP_DIRECTORY: usize = 3;
const SHOW_EXCLUDED: usize = 4;
/// Export's rows.
const EXPORT_HTML: usize = 0;
const EXPORT_XML: usize = 1;

/// A place in a file: its path, line and column.
pub type Place = (PathBuf, u32, u32);

/// A problem as listed.
#[derive(Clone, Debug, PartialEq)]
struct Problem {
    error: bool,
    /// A weak warning or a typo (D-710): listed with the warnings.
    weak: bool,
    /// A typo (D-725): the Typo icon.
    typo: bool,
    message: String,
    line: u32,
    col: u32,
}

/// What the window shows and what it's been asked, shared by its widgets
/// and the sync.
#[derive(Default)]
struct View {
    tree: Cell<Option<WidgetId>>,
    note: Cell<Option<WidgetId>>,
    scope: Cell<Scope>,
    query: RefCell<String>,
    options: Cell<Options>,
    dirty: Cell<bool>,
    /// Each node's place to go: a file's start, a problem's position.
    targets: RefCell<Vec<Option<(PathBuf, u32, u32)>>>,
    /// Which nodes are problems (not files or groups).
    problem_nodes: RefCell<Vec<bool>>,
    /// The header's tabs (File, Project Errors, Code Analysis), and
    /// whether they're to be set again (Code Analysis came or went).
    tabs: Cell<Option<WidgetId>>,
    retab: Cell<bool>,
    /// The toolbar, and the button clicked since the last sync.
    toolbar: Cell<Option<WidgetId>>,
    clicked: Cell<Option<usize>>,
    /// The split between the tree and the preview, the preview's box and
    /// its hint.
    split: Cell<Option<WidgetId>>,
    preview_box: Cell<Option<WidgetId>>,
    placeholder: Cell<Option<WidgetId>>,
    /// Files' icons, by name (the workbench's, as the Project tree's).
    icon_for: RefCell<Option<IconFor>>,
    /// The Code Analysis tab's problems (D-652), while it's there.
    analysis: RefCell<Option<FileProblems>>,
    /// The Inspection Results tab's (D-712), while it's there; and the
    /// items under each node of its tree.
    inspection: RefCell<Option<crate::inspect_code::InspectionResults>>,
    items_of: RefCell<Vec<Vec<usize>>>,
    /// Profiles' tabs (S23): each one's title, what it last found (none
    /// until its check has run), and whether to run it again.
    contributed: RefCell<Vec<(String, Option<FileProblems>, bool)>>,
    /// Each node's text and children, as last shown (for copying and the
    /// description).
    texts: RefCell<Vec<(String, Vec<u32>)>>,
    /// A right-click on a node, and where.
    menu_at: Cell<Option<(u32, (f32, f32))>>,
    /// The window's content, and its filter field.
    host: Cell<Option<WidgetId>>,
    filter: Cell<Option<WidgetId>>,
}

pub struct Problems {
    view: Rc<View>,
    /// What's shown: (scope, file, diagnostics generation, query).
    shown: Option<(Scope, Option<PathBuf>, u64, String)>,
    /// View Options' menu while it's open, and the row chosen.
    menu: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
    /// Show Quick Fixes was clicked on a problem: go there and list them.
    quick_fix: Option<Place>,
    /// The preview is on (off at first, as RustRover's).
    preview_on: bool,
    /// The preview's editor and its file, and the place it shows.
    preview: Option<(WidgetId, PathBuf)>,
    previewed: Option<Place>,
    /// Show Quick Fixes was last shown enabled.
    fix_enabled: bool,
    /// Rerun asked for; an export asked for (its text and file name);
    /// Export's menu while it's open.
    rerun: bool,
    export: Option<(String, String)>,
    export_menu: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
    /// The toolbar's Inspection Results buttons last shown enabled.
    inspection_tools: bool,
    /// The problems' context menu while it's open, and the row chosen;
    /// a row chosen, for the workbench.
    context: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
    chosen: Option<MenuChoice>,
    /// Show Problem Description's dialog while it's open.
    describe: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
}

impl Default for Problems {
    fn default() -> Self {
        let view = Rc::new(View::default());
        view.dirty.set(true);
        Self {
            view,
            shown: None,
            menu: None,
            quick_fix: None,
            preview_on: false,
            preview: None,
            previewed: None,
            fix_enabled: true,
            rerun: false,
            export: None,
            export_menu: None,
            inspection_tools: true,
            context: None,
            chosen: None,
            describe: None,
        }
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

impl Problems {
    /// The Problems tool window (bottom, ⌘6); files' icons from `icon_for`
    /// (by name).
    pub fn tool_window(&self, icon_for: Rc<dyn Fn(&str) -> Icon>) -> ToolWindow {
        let view = self.view.clone();
        let tab_view = self.view.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: "problems".into(),
            title: "Problems".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_problems().clone()),
            stripe_label: "!".into(),
            keys: Some("cmd+6".into()),
            open: false,
            title_widget: None,
            // File and Project Errors as the header's tabs (D-445).
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let v = tab_view.clone();
                let closing = tab_view.clone();
                let mut bar = TabBar::new()
                    .inline()
                    .small()
                    .on_select(move |_, i| {
                        let scope = tab_scopes(&v).get(i).copied().unwrap_or_default();
                        if v.scope.replace(scope) != scope {
                            v.dirty.set(true);
                        }
                    })
                    // Code Analysis and Inspection Results close; File and
                    // Project Errors don't.
                    .on_close(move |_, i| {
                        match tab_scopes(&closing).get(i) {
                            Some(Scope::Analysis) => {
                                closing.analysis.borrow_mut().take();
                            }
                            Some(Scope::Inspection) => {
                                closing.inspection.borrow_mut().take();
                            }
                            _ => return,
                        }
                        closing.scope.set(Scope::File);
                        closing.dirty.set(true);
                        closing.retab.set(true);
                    });
                bar.set_tabs(scope_tabs(&tab_view), Some(0));
                let bar = tree.add(bar);
                tab_view.tabs.set(Some(bar));
                bar
            })),
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                *view.icon_for.borrow_mut() = Some(icon_for.clone());
                content(tree, view.clone(), wb.clone())
            }),
        }
    }

    /// Analyze code's problems (D-652) in the Code Analysis tab, shown.
    pub fn show_analysis(&mut self, problems: Vec<(PathBuf, Vec<Diagnostic>)>) {
        *self.view.analysis.borrow_mut() = Some(problems);
        self.view.scope.set(Scope::Analysis);
        self.view.retab.set(true);
        self.view.dirty.set(true);
    }

    /// Inspect Code's results (D-712) in the Inspection Results tab,
    /// shown.
    pub fn show_inspection(&mut self, results: crate::inspect_code::InspectionResults) {
        *self.view.inspection.borrow_mut() = Some(results);
        self.view.scope.set(Scope::Inspection);
        self.view.retab.set(true);
        self.view.dirty.set(true);
    }

    /// The Inspection Results tab's results, if it's there (tests).
    #[cfg(test)]
    pub fn inspection(&self) -> Option<crate::inspect_code::InspectionResults> {
        self.view.inspection.borrow().clone()
    }

    /// Rerun was clicked (D-712).
    pub fn take_rerun(&mut self) -> bool {
        std::mem::take(&mut self.rerun)
    }

    /// An export was asked for: its text and file name (D-712).
    pub fn take_export(&mut self) -> Option<(String, String)> {
        self.export.take()
    }

    /// Show the problems if they, the file, the scope or the filter
    /// changed since last time. `generation` changes whenever any
    /// diagnostics arrive; `project` lists every file's (asked for only
    /// in the Project scope).
    pub fn sync(
        &mut self,
        tree: &mut WidgetTree,
        file: Option<&Path>,
        diagnostics: &[Diagnostic],
        generation: u64,
        root: &Path,
        project: impl FnOnce() -> Vec<(PathBuf, Vec<Diagnostic>)>,
    ) {
        self.sync_toolbar(tree);
        let scope = self.view.scope.get();
        let query = self.view.query.borrow().clone();
        let key = (
            scope,
            file.map(Path::to_path_buf),
            generation,
            query.clone(),
        );
        let dirty = self.view.dirty.replace(false);
        if !dirty && self.shown.as_ref() == Some(&key) {
            return;
        }
        self.shown = Some(key);
        let files: Vec<(PathBuf, Vec<Problem>)> = match scope {
            Scope::File => file
                .map(|f| vec![(f.to_path_buf(), problems(diagnostics))])
                .unwrap_or_default(),
            Scope::Inspection => Vec::new(),
            Scope::Contributed(i) => {
                let mut all: Vec<(PathBuf, Vec<Problem>)> = self
                    .view
                    .contributed
                    .borrow()
                    .get(i)
                    .and_then(|c| c.1.clone())
                    .unwrap_or_default()
                    .iter()
                    .map(|(p, d)| (p.clone(), problems(d)))
                    .filter(|(_, p)| !p.is_empty())
                    .collect();
                all.sort_by(|a, b| a.0.cmp(&b.0));
                all
            }
            Scope::Analysis => {
                let mut all: Vec<(PathBuf, Vec<Problem>)> = self
                    .view
                    .analysis
                    .borrow()
                    .iter()
                    .flatten()
                    .map(|(p, d)| (p.clone(), problems(d)))
                    .filter(|(_, p)| !p.is_empty())
                    .collect();
                all.sort_by(|a, b| a.0.cmp(&b.0));
                all
            }
            // Errors only, as RustRover's Project Errors.
            Scope::Project => {
                let mut all: Vec<(PathBuf, Vec<Problem>)> = project()
                    .into_iter()
                    .map(|(p, d)| {
                        let mut list = problems(&d);
                        list.retain(|x| x.error);
                        (p, list)
                    })
                    .filter(|(_, p)| !p.is_empty())
                    .collect();
                all.sort_by(|a, b| a.0.cmp(&b.0));
                all
            }
        };
        let icon_for = self.view.icon_for.borrow().clone();
        let icon = |name: &str| match &icon_for {
            Some(f) => f(name),
            None => oxide_ui::icons::for_file(name).clone(),
        };
        let mut opts = self.view.options.get();
        if scope == Scope::Project {
            opts.show = Show::Errors;
        }
        let r = if scope == Scope::Inspection {
            let results = self.view.inspection.borrow().clone().unwrap_or_default();
            let (r, items) = inspection_rows(&results.items, &query, root, &icon, opts);
            *self.view.items_of.borrow_mut() = items;
            r
        } else {
            rows(&files, &query, root, &icon, opts)
        };
        let shown = r.nodes.len() > 1;
        let note = match (scope, file, shown, query.is_empty()) {
            (_, _, true, _) => None,
            (_, _, false, false) => Some("Nothing matches".to_string()),
            (Scope::File, None, ..) => Some("No file open".to_string()),
            (Scope::File, Some(f), ..) => Some(format!(
                "No problems in {}",
                f.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            )),
            (Scope::Project, ..) => Some("No errors found in the project".to_string()),
            (Scope::Contributed(i), ..)
                if self
                    .view
                    .contributed
                    .borrow()
                    .get(i)
                    .is_some_and(|c| c.1.is_none()) =>
            {
                Some("Checking…".to_string())
            }
            (Scope::Analysis | Scope::Inspection | Scope::Contributed(_), ..) => {
                Some("No problems found".to_string())
            }
        };
        let (Some(list), Some(label)) = (self.view.tree.get(), self.view.note.get()) else {
            return;
        };
        if let Some(l) = tree.get_mut::<Label>(label) {
            l.set_text(note.clone().unwrap_or_default());
        }
        tree.set_hidden(label, note.is_none());
        tree.set_hidden(list, !shown);
        *self.view.targets.borrow_mut() = r.targets;
        *self.view.problem_nodes.borrow_mut() = r.nodes.iter().map(|n| !n.is_dir).collect();
        *self.view.texts.borrow_mut() = r
            .nodes
            .iter()
            .map(|n| (n.name.to_string(), n.children.clone()))
            .collect();
        if let Some(v) = tree.get_mut::<TreeView>(list) {
            v.set_tree(FileTree {
                root: PathBuf::new(),
                nodes: r.nodes,
                mounts: Vec::new(),
            });
            v.set_node_icons(r.icons);
            v.set_node_details(r.details);
            v.set_node_spans(r.spans);
            // Files open: their problems are what's to see.
            v.expand_all();
        }
        tree.set_needs_layout();
    }
}

impl Problems {
    /// The toolbar's clicks, View Options' choice, and Show Quick Fixes
    /// enabled only on a problem.
    fn sync_toolbar(&mut self, tree: &mut WidgetTree) {
        match self.view.clicked.take() {
            Some(VIEW_OPTIONS) => self.show_options(tree),
            Some(QUICK_FIX) => self.quick_fix = self.selected_problem(tree),
            Some(PREVIEW) => self.toggle_preview(tree),
            Some(RERUN) => self.rerun = true,
            Some(EXCLUDE) => self.toggle_excluded(tree),
            Some(EXPORT) => self.show_export(tree),
            _ => {}
        }
        if let Some((menu, chosen)) = self.export_menu.take() {
            match chosen.get() {
                Some(row) => {
                    tree.close_overlay(menu);
                    self.export = self.export_text(row == EXPORT_XML);
                }
                None if tree.is_overlay(menu) => self.export_menu = Some((menu, chosen)),
                None => {}
            }
        }
        let tools = self.view.scope.get() == Scope::Inspection;
        if tools != self.inspection_tools {
            self.inspection_tools = tools;
            if let Some(bar) = self.view.toolbar.get() {
                for i in [RERUN, EXCLUDE, EXPORT] {
                    if let Some(r) = tree
                        .get_mut_quiet::<IconBar>(bar)
                        .and_then(|b| b.set_enabled(i, tools))
                    {
                        tree.invalidate(r);
                    }
                }
            }
        }
        // Code Analysis came or went: the tabs again.
        if self.view.retab.replace(false)
            && let Some(bar) = self.view.tabs.get()
            && let Some(b) = tree.get_mut::<TabBar>(bar)
        {
            let r = b.set_tabs(scope_tabs(&self.view), None);
            tree.invalidate(r);
        }
        // The tab clicked shows selected (the bar only reports it).
        let scope = self.view.scope.get();
        let tab = tab_scopes(&self.view)
            .iter()
            .position(|s| *s == scope)
            .unwrap_or(0);
        if let Some(bar) = self.view.tabs.get()
            && let Some(b) = tree.get_mut_quiet::<TabBar>(bar)
            && b.selected() != Some(tab)
        {
            for r in b.set_selected(Some(tab)) {
                tree.invalidate(r);
            }
        }
        if let Some((menu, chosen)) = self.menu.take() {
            match chosen.get() {
                Some(row) => {
                    tree.close_overlay(menu);
                    let opts = choose_option(self.view.options.get(), row);
                    if opts != self.view.options.get() {
                        self.view.options.set(opts);
                        self.view.dirty.set(true);
                    }
                }
                None if tree.is_overlay(menu) => self.menu = Some((menu, chosen)),
                None => {}
            }
        }
        // The problems' context menu (S23).
        if let Some((node, at)) = self.view.menu_at.take() {
            self.show_context(tree, node, at);
        }
        if let Some((menu, chosen)) = self.context.take() {
            match chosen.get() {
                Some(row) => {
                    tree.close_overlay(menu);
                    match MENU.get(row).map(|m| m.0) {
                        Some(MenuChoice::QuickFixes) => {
                            self.quick_fix = self.selected_problem(tree);
                        }
                        Some(MenuChoice::Describe) => self.describe(tree),
                        other => self.chosen = other,
                    }
                }
                None if tree.is_overlay(menu) => self.context = Some((menu, chosen)),
                None => {}
            }
        }
        if let Some((d, answer)) = self.describe.take() {
            if answer.get().is_some() {
                tree.close_overlay(d);
            } else if tree.is_overlay(d) {
                self.describe = Some((d, answer));
            }
        }
        let enabled = self.selected_problem(tree).is_some();
        if enabled != self.fix_enabled {
            self.fix_enabled = enabled;
            if let Some(bar) = self.view.toolbar.get()
                && let Some(b) = tree.get_mut_quiet::<IconBar>(bar)
                && let Some(r) = b.set_enabled(QUICK_FIX, enabled)
            {
                tree.invalidate(r);
            }
        }
    }

    /// View Options' menu (RustRover's eye): Show Errors, Show Warnings
    /// (not in Project Errors), Group by Severity; a check on those on.
    fn show_options(&mut self, tree: &mut WidgetTree) {
        if let Some((m, _)) = self.menu.take()
            && tree.is_overlay(m)
        {
            tree.close_overlay(m);
            return;
        }
        let Some(bar) = self.view.toolbar.get() else {
            return;
        };
        let Some(r) = tree
            .get_mut_quiet::<IconBar>(bar)
            .map(|b| b.button_rect(VIEW_OPTIONS))
        else {
            return;
        };
        let entries = option_rows(self.view.options.get(), self.view.scope.get());
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, (r.x + r.w, r.y), chosen.clone());
        self.menu = Some((menu, chosen));
    }

    /// Exclude (or Include) the selected node's problems (D-712): an
    /// excluded one shows struck through, or not at all unless Show
    /// Excluded is on.
    fn toggle_excluded(&mut self, tree: &mut WidgetTree) {
        let Some(node) = self.selected_node(tree) else {
            return;
        };
        let items = self
            .view
            .items_of
            .borrow()
            .get(node)
            .cloned()
            .unwrap_or_default();
        let mut results = self.view.inspection.borrow_mut();
        let Some(results) = results.as_mut() else {
            return;
        };
        let exclude = items
            .iter()
            .any(|&i| results.items.get(i).is_some_and(|x| !x.excluded));
        for i in items {
            if let Some(x) = results.items.get_mut(i) {
                x.excluded = exclude;
            }
        }
        self.view.dirty.set(true);
    }

    /// Export's menu: HTML or XML.
    fn show_export(&mut self, tree: &mut WidgetTree) {
        let Some(bar) = self.view.toolbar.get() else {
            return;
        };
        let Some(r) = tree
            .get_mut_quiet::<IconBar>(bar)
            .map(|b| b.button_rect(EXPORT))
        else {
            return;
        };
        let entries = vec![
            MenuRow::new("Export to HTML", EXPORT_HTML).into(),
            MenuRow::new("Export to XML", EXPORT_XML).into(),
        ];
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, (r.x + r.w, r.y), chosen.clone());
        self.export_menu = Some((menu, chosen));
    }

    /// The results as HTML or XML, and a file name for them.
    fn export_text(&self, xml: bool) -> Option<(String, String)> {
        let results = self.view.inspection.borrow().clone()?;
        let options = self.view.options.get();
        let kept: Vec<&InspectionItem> = results
            .items
            .iter()
            .filter(|i| options.show_excluded || !i.excluded)
            .collect();
        Some(if xml {
            (export_xml(&kept), "inspection-results.xml".into())
        } else {
            (
                export_html(&results.title, &kept),
                "inspection-results.html".into(),
            )
        })
    }

    /// The selected node's place, if it's a problem.
    fn selected_problem(&self, tree: &mut WidgetTree) -> Option<Place> {
        let node = self.selected_node(tree)?;
        if !self.view.problem_nodes.borrow().get(node).copied()? {
            return None;
        }
        self.view.targets.borrow().get(node).cloned().flatten()
    }

    /// The selected node, while the tree shows.
    fn selected_node(&self, tree: &mut WidgetTree) -> Option<usize> {
        let list = self.view.tree.get()?;
        if tree.is_hidden(list) {
            return None;
        }
        Some(tree.get_mut_quiet::<TreeView>(list)?.selected_node() as usize)
    }

    /// Preview Source on or off: the pane slides open or shut.
    fn toggle_preview(&mut self, tree: &mut WidgetTree) {
        self.preview_on = !self.preview_on;
        if let Some(bar) = self.view.toolbar.get()
            && let Some(b) = tree.get_mut_quiet::<IconBar>(bar)
            && let Some(r) = b.set_on(PREVIEW, self.preview_on)
        {
            tree.invalidate(r);
        }
        if let Some(split) = self.view.split.get() {
            oxide_ui::kit::widgets::set_pane_visible(tree, split, self.preview_on, true);
        }
    }

    /// The context menu over `node` (selected first) at `at`.
    fn show_context(&mut self, tree: &mut WidgetTree, node: u32, at: (f32, f32)) {
        let Some(list) = self.view.tree.get() else {
            return;
        };
        if let Some(v) = tree.get_mut::<TreeView>(list) {
            v.select_node(node);
        }
        let problem = self.selected_problem(tree).is_some();
        let target = self
            .view
            .targets
            .borrow()
            .get(node as usize)
            .cloned()
            .flatten()
            .is_some();
        let entries: Vec<MenuEntry> = MENU
            .iter()
            .enumerate()
            .map(|(i, (choice, title, keys))| {
                let enabled = match choice {
                    MenuChoice::JumpToSource => target,
                    MenuChoice::QuickFixes | MenuChoice::Describe => problem,
                    MenuChoice::Copy => true,
                };
                let mut row = MenuRow::new(*title, i).keys(*keys);
                row.enabled = enabled;
                MenuEntry::Item(row)
            })
            .collect();
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, at, chosen.clone());
        self.context = Some((menu, chosen));
    }

    /// Show Problem Description: the selected problem's whole message,
    /// and where it is, in a dialog.
    fn describe(&mut self, tree: &mut WidgetTree) {
        let Some((text, (path, line, col))) = self.selected_description(tree) else {
            return;
        };
        let place = format!(
            "{}:{}:{}",
            path.file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            line + 1,
            col + 1
        );
        let mut lines: Vec<&str> = text.lines().collect();
        lines.push("");
        lines.push(&place);
        let shown = oxide_ui::kit::widgets::Dialog::show(
            tree,
            "Problem Description",
            &lines,
            &["Close"],
            0,
            0,
        );
        self.describe = Some(shown);
    }

    /// Show Problem Description's dialog is open (tests).
    #[cfg(test)]
    pub fn describing(&self, tree: &WidgetTree) -> bool {
        self.describe
            .as_ref()
            .is_some_and(|(d, _)| tree.is_overlay(*d))
    }

    /// Choose a context menu row on `node` (tests).
    #[cfg(test)]
    pub fn choose_for_tests(&mut self, tree: &mut WidgetTree, node: u32, choice: MenuChoice) {
        self.show_context(tree, node, (0.0, 0.0));
        let i = MENU.iter().position(|m| m.0 == choice).unwrap();
        if let Some((_, c)) = &self.context {
            c.set(Some(i));
        }
        self.sync_toolbar(tree);
    }

    /// Focus the list, select `node` (tests).
    #[cfg(test)]
    pub fn select_for_tests(&mut self, tree: &mut WidgetTree, node: u32) {
        let list = self.view.tree.get().unwrap();
        let shown = !tree.is_hidden(list);
        tree.set_focus(Some(if shown {
            list
        } else {
            self.view.filter.get().unwrap()
        }));
        if let Some(v) = tree.get_mut::<TreeView>(list) {
            v.select_node(node);
        }
    }

    /// Preview Source clicked (tests).
    #[cfg(test)]
    pub fn toggle_preview_for_tests(&mut self, tree: &mut WidgetTree) {
        self.toggle_preview(tree);
    }

    /// The nodes as listed: their text (tests).
    #[cfg(test)]
    pub fn texts(&self) -> Vec<String> {
        self.view
            .texts
            .borrow()
            .iter()
            .map(|t| t.0.clone())
            .collect()
    }

    /// A context menu row chosen (S23), for the workbench.
    pub fn take_menu_choice(&mut self) -> Option<MenuChoice> {
        self.chosen.take()
    }

    /// Whether the focus is anywhere in the window (its tabs' keys).
    pub fn focus_within(&self, tree: &WidgetTree) -> bool {
        let Some(host) = self.view.host.get() else {
            return false;
        };
        tree.focused()
            .is_some_and(|f| tree.is_descendant_or_self(f, host))
    }

    /// Whether the window is on screen.
    pub fn is_showing(&self, tree: &WidgetTree) -> bool {
        self.view
            .toolbar
            .get()
            .is_some_and(|b| tree.frame(b).w > 0.0)
    }

    /// Whether the list has the keyboard focus.
    pub fn has_focus(&self, tree: &WidgetTree) -> bool {
        let Some(list) = self.view.tree.get() else {
            return false;
        };
        tree.focused()
            .is_some_and(|f| !tree.is_hidden(list) && tree.is_descendant_or_self(f, list))
    }

    /// Where the selected row goes: a problem's place, a file's start.
    pub fn selected_place(&self, tree: &mut WidgetTree) -> Option<Place> {
        let node = self.selected_node(tree)?;
        self.view.targets.borrow().get(node).cloned().flatten()
    }

    /// The selected problem's description, or each problem's under the
    /// selected file or group, a line each (IntelliJ's Copy Problem
    /// Description).
    pub fn selected_text(&self, tree: &mut WidgetTree) -> Option<String> {
        let node = self.selected_node(tree)?;
        let texts = self.view.texts.borrow();
        let problems = self.view.problem_nodes.borrow();
        let mut out = Vec::new();
        let mut stack = vec![node as u32];
        while let Some(n) = stack.pop() {
            let Some((text, children)) = texts.get(n as usize) else {
                continue;
            };
            if problems.get(n as usize).copied().unwrap_or(false) {
                out.push(text.clone());
            }
            stack.extend(children.iter().rev());
        }
        (!out.is_empty()).then(|| out.join("\n"))
    }

    /// The selected problem: its description and place (Show Problem
    /// Description).
    pub fn selected_description(&self, tree: &mut WidgetTree) -> Option<(String, Place)> {
        let place = self.selected_problem(tree)?;
        let node = self.selected_node(tree)?;
        let text = self.view.texts.borrow().get(node)?.0.clone();
        Some((text, place))
    }

    /// The next (or previous) tab, round (⌘⇧] and ⌘⇧[, S23).
    pub fn cycle_tab(&mut self, forward: bool) {
        let scopes = tab_scopes(&self.view);
        let at = scopes
            .iter()
            .position(|s| *s == self.view.scope.get())
            .unwrap_or(0);
        let n = scopes.len();
        let next = if forward {
            (at + 1) % n
        } else {
            (at + n - 1) % n
        };
        self.view.scope.set(scopes[next]);
        self.view.dirty.set(true);
    }

    /// Profiles' tabs (S23), by title: kept where their titles are the
    /// same, each to be checked when shown.
    pub fn set_contributed(&mut self, titles: Vec<String>) {
        let mut c = self.view.contributed.borrow_mut();
        let same = c.len() == titles.len() && c.iter().zip(&titles).all(|(a, b)| a.0 == *b);
        if same {
            return;
        }
        *c = titles.into_iter().map(|t| (t, None, true)).collect();
        drop(c);
        if matches!(self.view.scope.get(), Scope::Contributed(_)) {
            self.view.scope.set(Scope::File);
        }
        self.view.retab.set(true);
        self.view.dirty.set(true);
    }

    /// A profile's tab to check now: the one shown, if it's due (once).
    pub fn take_contributed_due(&mut self) -> Option<usize> {
        let Scope::Contributed(i) = self.view.scope.get() else {
            return None;
        };
        let mut c = self.view.contributed.borrow_mut();
        let due = c.get_mut(i)?;
        std::mem::take(&mut due.2).then_some(i)
    }

    /// Profiles' tabs to check again (files were saved).
    pub fn contributed_stale(&mut self) {
        for c in self.view.contributed.borrow_mut().iter_mut() {
            c.2 = true;
        }
    }

    /// What a profile's tab's check found.
    pub fn set_contributed_result(&mut self, i: usize, found: FileProblems) {
        if let Some(c) = self.view.contributed.borrow_mut().get_mut(i) {
            c.1 = Some(found);
        }
        if self.view.scope.get() == Scope::Contributed(i) {
            self.view.dirty.set(true);
        }
    }

    /// Show Quick Fixes was clicked on a problem: where it is (the
    /// workbench goes there and lists them, as ⌥Enter).
    pub fn take_quick_fix(&mut self) -> Option<Place> {
        self.quick_fix.take()
    }

    /// The preview follows the selection (a file's start, a problem's
    /// place): returns a place whose file needs an editor made (by the
    /// workbench, then [`set_preview_editor`](Self::set_preview_editor)).
    /// Within the file shown, it just moves there.
    pub fn sync_preview(&mut self, tree: &mut WidgetTree) -> Option<Place> {
        let wanted = if self.preview_on {
            self.selected_node(tree)
                .and_then(|n| self.view.targets.borrow().get(n).cloned().flatten())
        } else {
            None
        };
        if self.previewed == wanted {
            return None;
        }
        self.previewed = wanted.clone();
        let Some(place) = wanted else {
            if let Some((e, _)) = self.preview.take() {
                tree.remove(e);
            }
            if let Some(h) = self.view.placeholder.get() {
                tree.set_hidden(h, false);
            }
            return None;
        };
        match &self.preview {
            Some((e, p)) if *p == place.0 => {
                point_at(tree, *e, &place);
                None
            }
            _ => {
                if let Some((e, _)) = self.preview.take() {
                    tree.remove(e);
                }
                Some(place)
            }
        }
    }

    /// The preview's editor for `place`'s file (read-only), there.
    pub fn set_preview_editor(&mut self, tree: &mut WidgetTree, editor: EditorView, place: &Place) {
        let Some(b) = self.view.preview_box.get() else {
            return;
        };
        if let Some(h) = self.view.placeholder.get() {
            tree.set_hidden(h, true);
        }
        let e = tree.add_child(b, editor);
        self.preview = Some((e, place.0.clone()));
        point_at(tree, e, place);
        let f = tree.frame(b);
        tree.invalidate(f);
    }

    /// The preview's editor and file, if it shows one.
    pub fn preview(&self) -> Option<(WidgetId, PathBuf)> {
        self.preview.clone()
    }
}

/// The preview's caret at `place`, centred.
fn point_at(tree: &mut WidgetTree, e: WidgetId, place: &Place) {
    if let Some(v) = tree.get_mut::<EditorView>(e) {
        v.go_to(place.1, place.2);
    }
}

/// The scopes of the header's tabs, in order.
fn tab_scopes(view: &View) -> Vec<Scope> {
    let mut out = vec![Scope::File, Scope::Project];
    out.extend((0..view.contributed.borrow().len()).map(Scope::Contributed));
    if view.analysis.borrow().is_some() {
        out.push(Scope::Analysis);
    }
    if view.inspection.borrow().is_some() {
        out.push(Scope::Inspection);
    }
    out
}

/// The header's tabs: File and Project Errors, neither closable, then
/// Code Analysis and Inspection Results while they're there.
fn scope_tabs(view: &View) -> Vec<TabItem> {
    let mut tabs = analysis_tabs(false);
    // Profiles' (S23), neither closable.
    tabs.extend(view.contributed.borrow().iter().map(|(t, ..)| TabItem {
        title: t.clone(),
        fixed: true,
        ..Default::default()
    }));
    if view.analysis.borrow().is_some() {
        tabs.push(TabItem {
            title: "Code Analysis".into(),
            ..Default::default()
        });
    }
    if let Some(r) = view.inspection.borrow().as_ref() {
        tabs.push(TabItem {
            title: format!("Inspection Results: {}", r.title),
            ..Default::default()
        });
    }
    tabs
}

fn analysis_tabs(analysis: bool) -> Vec<TabItem> {
    let mut tabs: Vec<TabItem> = ["File", "Project Errors"]
        .into_iter()
        .map(|t| TabItem {
            title: t.into(),
            fixed: true,
            ..Default::default()
        })
        .collect();
    if analysis {
        tabs.push(TabItem {
            title: "Code Analysis".into(),
            ..Default::default()
        });
    }
    tabs
}

/// The severities `show` lets through: (errors, warnings).
fn shown(show: Show) -> (bool, bool) {
    match show {
        Show::All => (true, true),
        Show::Errors => (true, false),
        Show::Warnings => (false, true),
    }
}

/// View Options' rows for `opts` in `scope`.
fn option_rows(opts: Options, scope: Scope) -> Vec<MenuEntry> {
    let check = |on: bool, row: MenuRow| {
        if on {
            row.icon(oxide_ui::icons::actions_checked())
        } else {
            row
        }
    };
    if scope == Scope::Inspection {
        return vec![
            check(opts.group, MenuRow::new("Group by Severity", GROUP)).into(),
            check(
                opts.by_directory,
                MenuRow::new("Group by Directory", GROUP_DIRECTORY),
            )
            .into(),
            MenuEntry::Separator,
            check(
                opts.show_excluded,
                MenuRow::new("Show Excluded", SHOW_EXCLUDED),
            )
            .into(),
        ];
    }
    let (errors, warnings) = shown(opts.show);
    // Project Errors lists errors only: its severities are fixed.
    let project = scope == Scope::Project;
    vec![
        check(errors || project, MenuRow::new("Show Errors", SHOW_ERRORS))
            .enabled(!project)
            .into(),
        check(
            warnings && !project,
            MenuRow::new("Show Warnings", SHOW_WARNINGS),
        )
        .enabled(!project)
        .into(),
        MenuEntry::Separator,
        check(opts.group, MenuRow::new("Group by Severity", GROUP)).into(),
    ]
}

/// `opts` after View Options' row `row`: a severity turned on or off (the
/// last one shown stays on), or grouping toggled.
fn choose_option(opts: Options, row: usize) -> Options {
    let (mut errors, mut warnings) = shown(opts.show);
    let mut group = opts.group;
    let (mut by_directory, mut show_excluded) = (opts.by_directory, opts.show_excluded);
    match row {
        SHOW_ERRORS => errors = !errors || !warnings,
        SHOW_WARNINGS => warnings = !warnings || !errors,
        GROUP => group = !group,
        GROUP_DIRECTORY => by_directory = !by_directory,
        SHOW_EXCLUDED => show_excluded = !show_excluded,
        _ => {}
    }
    let show = match (errors, warnings) {
        (true, false) => Show::Errors,
        (false, true) => Show::Warnings,
        _ => Show::All,
    };
    Options {
        show,
        group,
        by_directory,
        show_excluded,
    }
}

/// The window's widgets: the toolbar down the left, then the filter field
/// over the note and the tree, and the preview at the right.
fn content(tree: &mut WidgetTree, view: Rc<View>, wb: crate::WorkbenchHandle) -> WidgetId {
    let fill = |direction: FlexDirection| Style {
        flex_direction: direction,
        flex_grow: 1.0,
        flex_basis: Dimension::length(0.0),
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    };
    let host = tree.add(Panel::new(Style {
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::percent(1.0),
        },
        ..fill(FlexDirection::Column)
    }));
    // A hairline under the header, as the other bottom windows'.
    crate::build::hairline(tree, host, false);
    let row = tree.add_child(host, Panel::new(fill(FlexDirection::Row)));
    // The toolbar (D-445): View Options, Show Quick Fixes, Preview Source.
    let side = tree.add_child(
        row,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(2.0),
                right: LengthPercentage::length(2.0),
                top: LengthPercentage::length(2.0),
                bottom: LengthPercentage::length(0.0),
            },
            ..Default::default()
        }),
    );
    let v = view.clone();
    let bar = tree.add_child(
        side,
        IconBar::new(vec![
            (
                oxide_ui::icons::general_show().clone(),
                "View Options".into(),
            ),
            (
                oxide_ui::icons::intention_bulb().clone(),
                "Show Quick Fixes  ⌥⏎".into(),
            ),
            (oxide_ui::icons::preview().clone(), "Preview Source".into()),
            (
                oxide_ui::icons::refresh().clone(),
                "Rerun Inspection".into(),
            ),
            (
                oxide_ui::icons::general_remove().clone(),
                "Exclude / Include".into(),
            ),
            (oxide_ui::icons::export().clone(), "Export".into()),
        ])
        .vertical()
        .small_hover()
        .menu_mark(VIEW_OPTIONS)
        .on_click(move |_, i| v.clicked.set(Some(i))),
    );
    view.toolbar.set(Some(bar));
    crate::build::hairline(tree, row, true);
    // The list: the filter field, then the tree or a note.
    let list_box = tree.add(Panel::new(fill(FlexDirection::Column)));
    let field = tree.add_child(
        list_box,
        Panel::new(Style {
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(6.0),
                right: LengthPercentage::length(6.0),
                top: LengthPercentage::length(4.0),
                bottom: LengthPercentage::length(4.0),
            },
            ..Default::default()
        }),
    );
    let v = view.clone();
    let filter = tree.add_child(
        field,
        SearchField::new("Filter problems")
            .small()
            .dark()
            .on_change(move |_, text| {
                *v.query.borrow_mut() = text.trim().to_string();
                v.dirty.set(true);
            }),
    );
    // Centred in the window, as RustRover's "No problems in todos.rs".
    let centred = Style {
        margin: oxide_ui::kit::taffy::Rect {
            left: LengthPercentageAuto::auto(),
            right: LengthPercentageAuto::auto(),
            top: LengthPercentageAuto::auto(),
            bottom: LengthPercentageAuto::auto(),
        },
        ..Default::default()
    };
    let note = tree.add_child(
        list_box,
        Label::new("")
            .color(theme::TEXT_MUTED)
            .with_style(centred.clone()),
    );
    let v = view.clone();
    let mut list = TreeView::new(FileTree {
        root: PathBuf::new(),
        nodes: vec![node("", 0, 0, true)],
        mounts: Vec::new(),
    })
    .on_open_node(move |_, n| {
        if let Some(Some((path, line, col))) = v.targets.borrow().get(n as usize) {
            wb.open_at(path.clone(), (*line, *col));
        }
    });
    let m = view.clone();
    list = list.on_menu_node(move |_, n, at| m.menu_at.set(Some((n, at))));
    list.set_hide_root(true);
    list.set_indent_guides(true);
    let list = tree.add_child(list_box, list);
    tree.set_hidden(list, true);
    // The preview: the selected problem's file, or a hint.
    let preview_box = tree.add(
        Panel::new(fill(FlexDirection::Column))
            .background(theme::BG)
            .clipping(),
    );
    let hint = tree.add_child(
        preview_box,
        Label::new("Select a problem to preview")
            .color(theme::TEXT_MUTED)
            .with_style(centred),
    );
    let split = oxide_ui::kit::widgets::split(
        tree,
        row,
        list_box,
        preview_box,
        SplitOptions {
            min: 160.0,
            line: theme::SHELL.into(),
            grab: 10.0,
            ..SplitOptions::new(Axis::Horizontal, Side::Trailing, 560.0)
        },
    );
    // Off at first, as RustRover's.
    oxide_ui::kit::widgets::set_pane_visible(tree, split, false, false);
    view.split.set(Some(split));
    view.preview_box.set(Some(preview_box));
    view.placeholder.set(Some(hint));
    view.tree.set(Some(list));
    view.note.set(Some(note));
    view.host.set(Some(host));
    view.filter.set(Some(filter));
    view.dirty.set(true);
    host
}

/// Errors and warnings (hints and notes left out), errors first, then by
/// line.
fn problems(diagnostics: &[Diagnostic]) -> Vec<Problem> {
    let mut shown: Vec<&Diagnostic> = diagnostics
        .iter()
        .filter(|d| d.severity != Severity::Hint)
        .collect();
    shown.sort_by_key(|d| {
        (
            match d.severity {
                Severity::Error => 0,
                Severity::Warning => 1,
                _ => 2,
            },
            d.range.start.line,
            d.range.start.character,
        )
    });
    shown
        .into_iter()
        .map(|d| Problem {
            error: d.severity == Severity::Error,
            weak: d.severity == Severity::Information,
            typo: d.code.as_deref() == Some(crate::spell::TYPO),
            // The first line: rust-analyzer adds notes below it.
            message: d.message.lines().next().unwrap_or("").to_string(),
            line: d.range.start.line,
            col: d.range.start.character,
        })
        .collect()
}

/// Where `query` is in `text` (bytes), ignoring case.
fn found(text: &str, query: &str) -> Option<std::ops::Range<usize>> {
    if query.is_empty() {
        return None;
    }
    let (t, q) = (text.to_lowercase(), query.to_lowercase());
    let at = t.find(&q)?;
    // Lowercasing ASCII keeps byte offsets; other text: no highlight.
    Some(if t.len() == text.len() {
        at..at + q.len()
    } else {
        0..0
    })
}

/// The tree's nodes and what goes with them.
struct Rows {
    nodes: Vec<Node>,
    icons: Vec<Option<Icon>>,
    details: Vec<Option<Vec<String>>>,
    spans: Vec<Option<NodeSpans>>,
    targets: Vec<Option<(PathBuf, u32, u32)>>,
}

/// "2 errors, 1 warning" (and weak warnings, D-710).
fn counts(problems: &[&Problem]) -> String {
    let errors = problems.iter().filter(|p| p.error).count();
    let weak = problems.iter().filter(|p| p.weak).count();
    let warnings = problems.len() - errors - weak;
    let n = |k: usize, what: &str| format!("{k} {what}{}", if k == 1 { "" } else { "s" });
    let parts: Vec<String> = [
        (errors, "error"),
        (warnings, "warning"),
        (weak, "weak warning"),
    ]
    .into_iter()
    .filter(|(k, _)| *k > 0)
    .map(|(k, w)| n(k, w))
    .collect();
    if parts.is_empty() {
        n(0, "error")
    } else {
        parts.join(", ")
    }
}

/// Which severities show (D-310).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    #[default]
    All,
    Errors,
    Warnings,
}

/// How the tree is laid out: the severities shown, and whether files sit
/// under an Errors and a Warnings node.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub show: Show,
    pub group: bool,
    /// Inspection Results' (D-712): directories between an inspection and
    /// its files, and excluded problems shown (struck through).
    pub by_directory: bool,
    pub show_excluded: bool,
}

/// The tree for `files` filtered by `query`: a file matching keeps all its
/// problems, else only the problems matching. Files' icons from `icon`.
fn rows(
    files: &[(PathBuf, Vec<Problem>)],
    query: &str,
    root: &Path,
    icon: &dyn Fn(&str) -> Icon,
    opts: Options,
) -> Rows {
    let mut r = Rows {
        nodes: vec![node("", 0, 0, true)],
        icons: vec![None],
        details: vec![None],
        spans: vec![None],
        targets: vec![None],
    };
    let shows = |error: bool| match opts.show {
        Show::All => true,
        Show::Errors => error,
        Show::Warnings => !error,
    };
    if !opts.group {
        add_files(&mut r, 0, 1, files, query, root, icon, &|p| shows(p.error));
        return r;
    }
    for (error, title) in [(true, "Errors"), (false, "Warnings")] {
        if !shows(error) {
            continue;
        }
        let gid = r.nodes.len() as u32;
        r.nodes[0].children.push(gid);
        r.nodes.push(node(title, 0, 1, true));
        r.icons.push(Some(severity_icon(error)));
        r.details.push(None);
        r.spans.push(None);
        r.targets.push(None);
        let n = add_files(&mut r, gid, 2, files, query, root, icon, &|p| {
            p.error == error
        });
        if n == 0 {
            // No such problems: no node.
            r.nodes.truncate(gid as usize);
            r.icons.truncate(gid as usize);
            r.details.truncate(gid as usize);
            r.spans.truncate(gid as usize);
            r.targets.truncate(gid as usize);
            r.nodes[0].children.pop();
        } else {
            r.details[gid as usize] = Some(vec![n.to_string()]);
        }
    }
    r
}

fn severity_icon(error: bool) -> Icon {
    if error {
        oxide_ui::icons::problem_error().clone()
    } else {
        oxide_ui::icons::problem_warning().clone()
    }
}

/// Each of `files` with the problems `keep` and the query keep, under node
/// `parent` at `depth`; how many problems that was.
#[allow(clippy::too_many_arguments)]
fn add_files(
    r: &mut Rows,
    parent: u32,
    depth: u16,
    files: &[(PathBuf, Vec<Problem>)],
    query: &str,
    root: &Path,
    icon: &dyn Fn(&str) -> Icon,
    keep: &dyn Fn(&Problem) -> bool,
) -> usize {
    let hit = |text: &str| {
        found(text, query).map(|range| {
            let style = SpanStyle {
                color: MATCH.get(),
                bold: true,
                ..Default::default()
            };
            vec![(range, style)]
        })
    };
    let mut total = 0;
    for (path, problems) in files {
        let rel = path
            .strip_prefix(root)
            .unwrap_or(path)
            .display()
            .to_string();
        let file_hit = hit(&rel);
        let kept: Vec<&Problem> = problems
            .iter()
            .filter(|p| keep(p))
            .filter(|p| {
                query.is_empty() || file_hit.is_some() || found(&p.message, query).is_some()
            })
            .collect();
        if kept.is_empty() {
            continue;
        }
        total += kept.len();
        let id = r.nodes.len() as u32;
        r.nodes[parent as usize].children.push(id);
        r.nodes.push(node(&rel, parent, depth, true));
        let name = path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        r.icons.push(Some(icon(&name)));
        r.details.push(Some(vec![counts(&kept)]));
        r.spans.push(file_hit);
        r.targets.push(Some((path.clone(), 0, 0)));
        for p in kept {
            let pid = r.nodes.len() as u32;
            r.nodes[id as usize].children.push(pid);
            r.nodes.push(node(&p.message, id, depth + 1, false));
            r.icons.push(Some(if p.typo {
                oxide_ui::icons::problem_typo().clone()
            } else if p.weak {
                oxide_ui::icons::problem_weak_warning().clone()
            } else {
                severity_icon(p.error)
            }));
            r.details
                .push(Some(vec![format!(":{}:{}", p.line + 1, p.col + 1)]));
            r.spans.push(hit(&p.message));
            r.targets.push(Some((path.clone(), p.line, p.col)));
        }
    }
    total
}

/// Inspection Results' tree (D-712): by inspection (its groups joined,
/// "Rust ▸ Clippy ▸ Style"), each with its count; optionally under a
/// severity, and with directories between an inspection and its files;
/// each file's problems by line. Excluded problems struck through, or
/// left out. Also each node's items (for Exclude).
fn inspection_rows(
    items: &[InspectionItem],
    query: &str,
    root: &Path,
    icon: &dyn Fn(&str) -> Icon,
    opts: Options,
) -> (Rows, Vec<Vec<usize>>) {
    let mut r = Rows {
        nodes: vec![node("", 0, 0, true)],
        icons: vec![None],
        details: vec![None],
        spans: vec![None],
        targets: vec![None],
    };
    let mut under: Vec<Vec<usize>> = vec![Vec::new()];
    let rel = |p: &Path| p.strip_prefix(root).unwrap_or(p).display().to_string();
    let kept: Vec<usize> = (0..items.len())
        .filter(|&i| opts.show_excluded || !items[i].excluded)
        .filter(|&i| {
            let x = &items[i];
            query.is_empty()
                || found(&x.diagnostic.message, query).is_some()
                || found(&rel(&x.path), query).is_some()
                || found(&x.title, query).is_some()
        })
        .collect();
    #[allow(clippy::too_many_arguments)]
    fn add(
        r: &mut Rows,
        under: &mut Vec<Vec<usize>>,
        parent: u32,
        depth: u16,
        name: &str,
        icon: Option<Icon>,
        target: Option<Place>,
        dir: bool,
    ) -> u32 {
        let id = r.nodes.len() as u32;
        r.nodes[parent as usize].children.push(id);
        r.nodes.push(node(name, parent, depth, dir));
        r.icons.push(icon);
        r.details.push(None);
        r.spans.push(None);
        r.targets.push(target);
        under.push(Vec::new());
        id
    }
    let level_icon = |level: &str| match level {
        "Error" => oxide_ui::icons::problem_error().clone(),
        "Weak Warning" | "Grammar Error" => oxide_ui::icons::problem_weak_warning().clone(),
        "Typo" => oxide_ui::icons::problem_typo().clone(),
        _ => oxide_ui::icons::problem_warning().clone(),
    };
    // Severities (when grouped by them), in IntelliJ's order.
    let mut levels: Vec<String> = Vec::new();
    for &i in &kept {
        if !levels.contains(&items[i].level) {
            levels.push(items[i].level.clone());
        }
    }
    let rank = |l: &str| match l {
        "Error" => 0,
        "Warning" => 1,
        "Weak Warning" => 3,
        "Server Problem" => 2,
        "Grammar Error" => 4,
        "Typo" => 5,
        _ => 2,
    };
    levels.sort_by_key(|l| rank(l));
    let tops: Vec<Option<String>> = if opts.group {
        levels.into_iter().map(Some).collect()
    } else {
        vec![None]
    };
    for top in tops {
        let (base, depth0) = match &top {
            Some(l) => (
                add(&mut r, &mut under, 0, 1, l, Some(level_icon(l)), None, true),
                2,
            ),
            None => (0, 1),
        };
        let mine: Vec<usize> = kept
            .iter()
            .copied()
            .filter(|&i| top.as_ref().is_none_or(|l| items[i].level == *l))
            .collect();
        // Inspections, by group then title.
        let mut inspections: Vec<(String, String)> = Vec::new();
        for &i in &mine {
            let key = (items[i].group.join(" ▸ "), items[i].title.clone());
            if !inspections.contains(&key) {
                inspections.push(key);
            }
        }
        inspections.sort();
        for (group, title) in inspections {
            let of: Vec<usize> = mine
                .iter()
                .copied()
                .filter(|&i| items[i].group.join(" ▸ ") == group && items[i].title == title)
                .collect();
            let label = if group.is_empty() {
                title.clone()
            } else {
                format!("{group} ▸ {title}")
            };
            let ins = add(&mut r, &mut under, base, depth0, &label, None, None, true);
            let n = of.len();
            r.details[ins as usize] = Some(vec![format!(
                "{n} problem{}",
                if n == 1 { "" } else { "s" }
            )]);
            // Files (under their directories when asked), by path.
            let mut files: Vec<PathBuf> = Vec::new();
            for &i in &of {
                if !files.contains(&items[i].path) {
                    files.push(items[i].path.clone());
                }
            }
            files.sort();
            let mut dirs: Vec<(String, u32)> = Vec::new();
            for f in files {
                let (parent, depth) = if opts.by_directory {
                    let d = f
                        .parent()
                        .map(&rel)
                        .filter(|d| !d.is_empty())
                        .unwrap_or_else(|| ".".into());
                    let id = match dirs.iter().find(|(n, _)| *n == d) {
                        Some((_, id)) => *id,
                        None => {
                            let id = add(
                                &mut r,
                                &mut under,
                                ins,
                                depth0 + 1,
                                &d,
                                Some(oxide_ui::icons::folder().clone()),
                                None,
                                true,
                            );
                            dirs.push((d, id));
                            id
                        }
                    };
                    (id, depth0 + 2)
                } else {
                    (ins, depth0 + 1)
                };
                let name = if opts.by_directory {
                    f.file_name()
                        .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
                } else {
                    rel(&f)
                };
                let file_name = f
                    .file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                let fid = add(
                    &mut r,
                    &mut under,
                    parent,
                    depth,
                    &name,
                    Some(icon(&file_name)),
                    Some((f.clone(), 0, 0)),
                    true,
                );
                let mut probs: Vec<usize> =
                    of.iter().copied().filter(|&i| items[i].path == f).collect();
                probs.sort_by_key(|&i| {
                    let s = items[i].diagnostic.range.start;
                    (s.line, s.character)
                });
                for i in probs {
                    let x = &items[i];
                    let message = x
                        .diagnostic
                        .message
                        .lines()
                        .next()
                        .unwrap_or("")
                        .to_string();
                    let s = x.diagnostic.range.start;
                    let pid = add(
                        &mut r,
                        &mut under,
                        fid,
                        depth + 1,
                        &message,
                        Some(level_icon(&x.level)),
                        Some((x.path.clone(), s.line, s.character)),
                        false,
                    );
                    r.details[pid as usize] =
                        Some(vec![format!(":{}:{}", s.line + 1, s.character + 1)]);
                    if x.excluded {
                        r.spans[pid as usize] = Some(vec![(
                            0..message.len(),
                            SpanStyle {
                                strikethrough: true,
                                color: theme::TEXT_MUTED.get(),
                                ..Default::default()
                            },
                        )]);
                    } else if let Some(range) = found(&message, query) {
                        r.spans[pid as usize] = Some(vec![(
                            range,
                            SpanStyle {
                                color: MATCH.get(),
                                bold: true,
                                ..Default::default()
                            },
                        )]);
                    }
                    // The item under this node and every node above it.
                    let mut n = pid as usize;
                    loop {
                        under[n].push(i);
                        if n == 0 {
                            break;
                        }
                        n = r.nodes[n].parent as usize;
                    }
                }
            }
        }
    }
    (r, under)
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// IntelliJ's XML export's shape: a `<problems>` of `<problem>`s, each
/// with its file, line, inspection, severity and description.
fn export_xml(items: &[&InspectionItem]) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<problems>\n");
    for x in items {
        let s = x.diagnostic.range.start;
        out.push_str(&format!(
            "  <problem>\n    <file>{}</file>\n    <line>{}</line>\n    <column>{}</column>\n    <problem_class id=\"{}\" severity=\"{}\">{}</problem_class>\n    <description>{}</description>\n  </problem>\n",
            escape(&x.path.display().to_string()),
            s.line + 1,
            s.character + 1,
            escape(&x.id),
            escape(&x.level.to_uppercase()),
            escape(&x.title),
            escape(&x.diagnostic.message),
        ));
    }
    out.push_str("</problems>\n");
    out
}

/// The results as a page: a table per inspection.
fn export_html(title: &str, items: &[&InspectionItem]) -> String {
    let mut out = format!(
        "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\"><title>Inspection Results: {t}</title>\n<style>body{{font-family:sans-serif}} td,th{{padding:2px 8px;text-align:left}} h2{{font-size:1.1em}}</style></head>\n<body><h1>Inspection Results: {t}</h1>\n",
        t = escape(title)
    );
    let mut inspections: Vec<(String, String)> = Vec::new();
    for x in items {
        let key = (x.group.join(" ▸ "), x.title.clone());
        if !inspections.contains(&key) {
            inspections.push(key);
        }
    }
    inspections.sort();
    for (group, title) in inspections {
        out.push_str(&format!(
            "<h2>{} ▸ {}</h2>\n<table><tr><th>File</th><th>Line</th><th>Severity</th><th>Problem</th></tr>\n",
            escape(&group),
            escape(&title)
        ));
        for x in items
            .iter()
            .filter(|x| x.group.join(" ▸ ") == group && x.title == title)
        {
            out.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>\n",
                escape(&x.path.display().to_string()),
                x.diagnostic.range.start.line + 1,
                escape(&x.level),
                escape(&x.diagnostic.message),
            ));
        }
        out.push_str("</table>\n");
    }
    out.push_str("</body></html>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_lsp::{Position, Range};

    fn item(path: &str, title: &str, level: &str, line: u32) -> InspectionItem {
        InspectionItem {
            path: PathBuf::from("/p").join(path),
            id: title.to_lowercase(),
            title: title.into(),
            group: vec!["Rust".into(), "Clippy".into()],
            level: level.into(),
            diagnostic: diag(line, Severity::Warning, &format!("{title} here")),
            excluded: false,
        }
    }

    #[test]
    fn inspection_results_group_by_inspection_severity_and_directory() {
        let mut items = vec![
            item("src/a.rs", "Len zero", "Warning", 3),
            item("src/a.rs", "Len zero", "Warning", 1),
            item("src/b/c.rs", "Useless vec", "Weak Warning", 2),
            item("main.rs", "Len zero", "Warning", 0),
        ];
        let root = Path::new("/p");
        let (r, under) = inspection_rows(&items, "", root, &no_icon, Options::default());
        assert_eq!(
            names(&r),
            [
                "Rust ▸ Clippy ▸ Len zero 3 problems",
                "main.rs ",
                "Len zero here :1:5",
                "src/a.rs ",
                "Len zero here :2:5",
                "Len zero here :4:5",
                "Rust ▸ Clippy ▸ Useless vec 1 problem",
                "src/b/c.rs ",
                "Useless vec here :3:5",
            ]
        );
        assert_eq!(under[1].len(), 3);
        let opts = Options {
            group: true,
            by_directory: true,
            ..Default::default()
        };
        let (r, _) = inspection_rows(&items, "", root, &no_icon, opts);
        assert_eq!(names(&r)[0], "Warning ");
        assert_eq!(names(&r)[2], ". ");
        assert!(names(&r).contains(&"Weak Warning ".to_string()));
        assert!(names(&r).contains(&"src/b ".to_string()));
        // Excluded: gone, unless shown.
        items[0].excluded = true;
        let (r, _) = inspection_rows(&items, "", root, &no_icon, Options::default());
        assert_eq!(names(&r)[0], "Rust ▸ Clippy ▸ Len zero 2 problems");
        let xml = export_xml(&items.iter().collect::<Vec<_>>());
        assert!(
            xml.contains(
                "<problem_class id=\"len zero\" severity=\"WARNING\">Len zero</problem_class>"
            ),
            "{xml}"
        );
        let html = export_html("P on Project", &items.iter().collect::<Vec<_>>());
        assert!(
            html.contains("<h2>Rust ▸ Clippy ▸ Useless vec</h2>"),
            "{html}"
        );
    }

    fn diag(line: u32, severity: Severity, message: &str) -> Diagnostic {
        let p = Position { line, character: 4 };
        Diagnostic {
            range: Range { start: p, end: p },
            severity,
            message: message.into(),
            code: None,
            source: None,
            data: None,
            unnecessary: false,
            deprecated: false,
            href: None,
            related: Vec::new(),
        }
    }

    fn no_icon(name: &str) -> Icon {
        oxide_ui::icons::for_file(name).clone()
    }

    fn names(r: &Rows) -> Vec<String> {
        r.nodes[1..]
            .iter()
            .zip(&r.details[1..])
            .map(|(n, d)| format!("{} {}", n.name, d.as_ref().map_or("", |d| &d[0])))
            .collect()
    }

    #[test]
    fn errors_first_then_by_line_hints_left_out() {
        let ds = vec![
            diag(9, Severity::Warning, "unused variable"),
            diag(20, Severity::Error, "mismatched types\nexpected u32"),
            diag(3, Severity::Error, "cannot find value"),
            diag(1, Severity::Hint, "consider"),
        ];
        let files = vec![(PathBuf::from("/r/src/a.rs"), problems(&ds))];
        let r = rows(&files, "", Path::new("/r"), &no_icon, Options::default());
        assert_eq!(
            names(&r),
            [
                "src/a.rs 2 errors, 1 warning",
                "cannot find value :4:5",
                "mismatched types :21:5",
                "unused variable :10:5",
            ]
        );
        // Each problem goes to its place; the file to its start.
        assert_eq!(r.targets[2], Some((PathBuf::from("/r/src/a.rs"), 3, 4)));
        assert_eq!(r.targets[1], Some((PathBuf::from("/r/src/a.rs"), 0, 0)));
        assert_eq!(r.nodes[2].depth, 2);
    }

    #[test]
    fn the_filter_keeps_matching_problems_or_whole_files() {
        let files = vec![
            (
                PathBuf::from("/r/src/a.rs"),
                problems(&[
                    diag(1, Severity::Error, "mismatched types"),
                    diag(2, Severity::Warning, "unused import"),
                ]),
            ),
            (
                PathBuf::from("/r/src/b.rs"),
                problems(&[diag(5, Severity::Warning, "unused variable")]),
            ),
        ];
        let r = rows(
            &files,
            "UNUSED",
            Path::new("/r"),
            &no_icon,
            Options::default(),
        );
        assert_eq!(
            names(&r),
            [
                "src/a.rs 1 warning",
                "unused import :3:5",
                "src/b.rs 1 warning",
                "unused variable :6:5",
            ]
        );
        assert_eq!(r.spans[2].as_ref().unwrap()[0].0, 0..6, "the match lit");
        // A file's name matching keeps all its problems.
        let r = rows(
            &files,
            "b.rs",
            Path::new("/r"),
            &no_icon,
            Options::default(),
        );
        assert_eq!(names(&r), ["src/b.rs 1 warning", "unused variable :6:5"]);
        assert_eq!(
            rows(&files, "zzz", Path::new("/r"), &no_icon, Options::default())
                .nodes
                .len(),
            1
        );
    }

    /// Errors only, warnings only, and grouped by severity: an Errors and a
    /// Warnings node over the files, each with its count, none when empty
    /// (D-310).
    #[test]
    fn severities_filter_and_group() {
        let files = vec![
            (
                PathBuf::from("/r/a.rs"),
                problems(&[
                    diag(1, Severity::Error, "bad type"),
                    diag(2, Severity::Warning, "unused"),
                ]),
            ),
            (
                PathBuf::from("/r/b.rs"),
                problems(&[diag(3, Severity::Warning, "dead code")]),
            ),
        ];
        let opts = |show, group| Options {
            show,
            group,
            ..Default::default()
        };
        let r = rows(
            &files,
            "",
            Path::new("/r"),
            &no_icon,
            opts(Show::Errors, false),
        );
        assert_eq!(names(&r), ["a.rs 1 error", "bad type :2:5"]);
        let r = rows(
            &files,
            "",
            Path::new("/r"),
            &no_icon,
            opts(Show::Warnings, false),
        );
        assert_eq!(
            names(&r),
            [
                "a.rs 1 warning",
                "unused :3:5",
                "b.rs 1 warning",
                "dead code :4:5"
            ]
        );
        let r = rows(&files, "", Path::new("/r"), &no_icon, opts(Show::All, true));
        assert_eq!(
            names(&r),
            [
                "Errors 1",
                "a.rs 1 error",
                "bad type :2:5",
                "Warnings 2",
                "a.rs 1 warning",
                "unused :3:5",
                "b.rs 1 warning",
                "dead code :4:5",
            ]
        );
        assert_eq!((r.nodes[2].depth, r.nodes[3].depth), (2, 3));
        // Nothing to group: no node.
        let r = rows(
            &files,
            "dead",
            Path::new("/r"),
            &no_icon,
            opts(Show::All, true),
        );
        assert_eq!(
            names(&r),
            ["Warnings 1", "b.rs 1 warning", "dead code :4:5"]
        );
    }

    /// View Options (D-445): a check on what's on; a severity off leaves
    /// the other, the last one shown stays on; Project Errors' severities
    /// are fixed.
    #[test]
    fn view_options_choose_severities_and_grouping() {
        let all = Options::default();
        let errors = choose_option(all, SHOW_WARNINGS);
        assert_eq!(errors.show, Show::Errors);
        // The last one shown stays on.
        assert_eq!(choose_option(errors, SHOW_ERRORS).show, Show::Errors);
        assert_eq!(choose_option(errors, SHOW_WARNINGS).show, Show::All);
        assert_eq!(choose_option(all, SHOW_ERRORS).show, Show::Warnings);
        assert!(choose_option(all, GROUP).group);
        let rows = |o, scope| -> Vec<(String, bool, bool)> {
            option_rows(o, scope)
                .into_iter()
                .filter_map(|e| match e {
                    MenuEntry::Item(r) => Some((r.title, r.icon.is_some(), r.enabled)),
                    MenuEntry::Separator => None,
                })
                .collect()
        };
        assert_eq!(
            rows(errors, Scope::File),
            [
                ("Show Errors".into(), true, true),
                ("Show Warnings".into(), false, true),
                ("Group by Severity".into(), false, true),
            ]
        );
        let r = rows(all, Scope::Project);
        assert_eq!(r[0], ("Show Errors".into(), true, false));
        assert_eq!(r[1], ("Show Warnings".into(), false, false));
    }

    /// The scope switches what's listed: the active file, or every file
    /// reported (the project's list asked for only then); the note says
    /// why nothing shows.
    #[test]
    fn the_scope_chooses_the_file_or_the_project() {
        let mut tree = WidgetTree::new();
        let mut p = Problems::default();
        let host = content(&mut tree, p.view.clone(), crate::WorkbenchHandle::default());
        let _ = host;
        let a = [diag(1, Severity::Error, "in a")];
        let project = || {
            vec![
                (PathBuf::from("/r/a.rs"), a.to_vec()),
                (
                    PathBuf::from("/r/b.rs"),
                    vec![diag(2, Severity::Warning, "in b")],
                ),
            ]
        };
        let mut asked = false;
        p.sync(
            &mut tree,
            Some(Path::new("/r/a.rs")),
            &a,
            1,
            Path::new("/r"),
            || {
                asked = true;
                project()
            },
        );
        assert!(!asked, "the file scope doesn't need the project");
        let list = p.view.tree.get().unwrap();
        let count = |tree: &mut WidgetTree| tree.get_mut::<TreeView>(list).unwrap().row_count();
        assert_eq!(count(&mut tree), 2, "a.rs and its problem");
        p.view.scope.set(Scope::Project);
        p.sync(
            &mut tree,
            Some(Path::new("/r/a.rs")),
            &a,
            1,
            Path::new("/r"),
            project,
        );
        // Project Errors: errors only, so b.rs's warning isn't there.
        assert_eq!(count(&mut tree), 2, "a.rs's error, not b.rs's warning");
        // No file and the file scope: says so.
        p.view.scope.set(Scope::File);
        p.sync(&mut tree, None, &[], 2, Path::new("/r"), project);
        assert!(tree.is_hidden(list));
        let note = p.view.note.get().unwrap();
        assert!(!tree.is_hidden(note));
        assert_eq!(tree.get_mut::<Label>(note).unwrap().text(), "No file open");
    }
}
