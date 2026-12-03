//! The Cargo tool window (D-290), as RustRover's: a filter field over a
//! tree of the workspace, its packages (with their versions) and each
//! package's targets (an icon for their kind). The tree scrolls; typing in
//! the filter keeps the packages whose name, or a target's, contains what's
//! typed, matches highlighted and everything left open. Double-clicking a
//! target (or Enter) runs it as RustRover does (D-619): a binary or an
//! example runs, a test or bench target runs, a library builds; with ⌘
//! held it opens its source file instead. Enter on a package opens its
//! `Cargo.toml`.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::{Icon, SpanStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, SearchField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, NodeSpans, TreeView};

use crate::tooling::rust::{Package, icon};
use oxide_workbench::profile::RunRequest;

/// What the window shows and what it's been asked, shared by its widgets
/// and the sync (`CargoSync::poll` rebuilds the tree when it's `dirty`).
#[derive(Default)]
pub(crate) struct View {
    pub tree: Cell<Option<WidgetId>>,
    /// A line over the tree: syncing, a failure, no matches (hidden
    /// otherwise).
    pub note: Cell<Option<WidgetId>>,
    pub query: RefCell<String>,
    /// The last sync's packages, or why it failed; `None` before one ends.
    pub packages: RefCell<Option<Result<Vec<Package>, String>>>,
    /// The workspace's folder name (the tree's root).
    pub root_name: RefCell<String>,
    pub dirty: Cell<bool>,
    /// Each node's file: a target's source, a package's manifest.
    pub srcs: RefCell<Vec<Option<PathBuf>>>,
    /// Targets double-clicked, for the workbench to open.
    pub opens: RefCell<Vec<PathBuf>>,
    /// Each node's run (a target's, D-619), and those asked for.
    pub node_runs: RefCell<Vec<Option<RunRequest>>>,
    pub runs: RefCell<Vec<RunRequest>>,
    /// The packages open when a filter began, to open again when it's
    /// cleared (filtering opens everything).
    pub open_before: RefCell<Option<Vec<String>>>,
    /// This machine's target and those installed (D-602), once synced.
    pub targets: RefCell<(String, Vec<String>)>,
    /// Bumped by each sync's result (D-602).
    pub synced: Cell<u64>,
    /// Each node's path in the tree (its names from the root), to find a
    /// right-clicked row's node.
    pub node_paths: RefCell<Vec<PathBuf>>,
    /// A target's context menu while open (D-640): its overlay, the row
    /// chosen, and the target's node.
    pub menu: RefCell<Option<OpenMenu>>,
    /// Debugs and edits asked for from the menu (D-640).
    pub asks: RefCell<Vec<(RunRequest, oxide_workbench::profile::RunAsk)>>,
    /// Each Cargo project (D-753): its name, manifest, and packages (or
    /// why not); only the project's own: its packages at the top.
    pub projects: RefCell<Vec<CargoProject>>,
    pub own_only: Cell<bool>,
    /// The last sync had no Cargo project to read (D-753).
    pub no_projects: Cell<bool>,
    /// The projects' manifests as the settings have them (before a sync).
    pub manifests: RefCell<Vec<PathBuf>>,
    /// Detach asked for: the header's − (the selected project), or a
    /// project's menu (that one).
    pub detach_asked: Cell<bool>,
    pub detach: RefCell<Option<PathBuf>>,
    /// Each node's Cargo project (its manifest).
    pub node_projects: RefCell<Vec<Option<PathBuf>>>,
    /// Bumped when what the editors' notifications read changes (D-753).
    pub notices_gen: Cell<u64>,
}

/// A Cargo project (D-753): its name, its manifest, and its packages or
/// why not.
pub(crate) type CargoProject = (String, PathBuf, Result<Vec<Package>, String>);

/// An open menu: its overlay, the row chosen, the target's node.
pub(crate) type OpenMenu = (WidgetId, Rc<Cell<Option<usize>>>, u32);

/// The context menu's rows (D-640), IntelliJ's run context group's.
const MENU_RUN: usize = 0;
const MENU_DEBUG: usize = 1;
const MENU_EDIT: usize = 2;
const MENU_SOURCE: usize = 3;
const MENU_DETACH: usize = 4;

/// A target's context menu (D-640), as RustRover's (IntelliJ's run
/// context actions on it): Run '…' and Debug '…' (Debug for what runs a
/// program or tests), Modify Run Configuration…, then Jump to Source.
fn show_menu(cx: &mut oxide_ui::kit::EventCx, view: &View, node: u32, at: (f32, f32)) {
    use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
    let run = view
        .node_runs
        .borrow()
        .get(node as usize)
        .cloned()
        .flatten();
    let src = view.srcs.borrow().get(node as usize).cloned().flatten();
    let mut entries: Vec<MenuEntry> = Vec::new();
    // A Cargo project's node (D-753): Detach Cargo Project.
    if view.project_nodes(node) {
        entries.push(MenuRow::new("Detach Cargo Project", MENU_DETACH).into());
        entries.push(MenuEntry::Separator);
    }
    if let Some(r) = &run {
        let debuggable = r
            .values
            .get("args")
            .is_some_and(|a| a.starts_with("run ") || a.starts_with("test "));
        entries.push(
            MenuRow::new(format!("Run '{}'", r.name), MENU_RUN)
                .icon(oxide_ui::icons::run_run())
                .into(),
        );
        entries.push(
            MenuRow::new(format!("Debug '{}'", r.name), MENU_DEBUG)
                .icon(oxide_ui::icons::run_debug())
                .enabled(debuggable)
                .into(),
        );
        entries.push(MenuEntry::Separator);
        entries.push(MenuRow::new("Modify Run Configuration…", MENU_EDIT).into());
    }
    if src.is_some() {
        if !entries.is_empty() {
            entries.push(MenuEntry::Separator);
        }
        entries.push(MenuRow::new("Jump to Source", MENU_SOURCE).into());
    }
    if entries.is_empty() {
        return;
    }
    let chosen: Rc<Cell<Option<usize>>> = Rc::default();
    let menu = cx.show_overlay(
        ContextMenu::new(entries, chosen.clone()),
        oxide_render::Rect::new(at.0, at.1, 1.0, 1.0),
        oxide_ui::kit::OverlayOptions {
            placement: oxide_ui::kit::Placement::At,
            gap: 0.0,
            takes_keys_first: true,
            dismiss_on_outside_click: true,
            window: Default::default(),
        },
    );
    *view.menu.borrow_mut() = Some((menu, chosen, node));
}

/// The context menu's choice, once (D-640): a run, a debug, an edit or the
/// source asked for.
pub(crate) fn poll_menu(tree: &mut WidgetTree, view: &View) {
    let Some((menu, chosen, node)) = view.menu.borrow_mut().take() else {
        return;
    };
    let Some(i) = chosen.get() else {
        if tree.is_overlay(menu) {
            *view.menu.borrow_mut() = Some((menu, chosen, node));
        }
        return;
    };
    tree.close_overlay(menu);
    let run = view
        .node_runs
        .borrow()
        .get(node as usize)
        .cloned()
        .flatten();
    match (i, run) {
        (MENU_RUN, Some(r)) => view.runs.borrow_mut().push(r),
        (MENU_DEBUG, Some(r)) => view
            .asks
            .borrow_mut()
            .push((r, oxide_workbench::profile::RunAsk::Debug)),
        (MENU_EDIT, Some(r)) => view
            .asks
            .borrow_mut()
            .push((r, oxide_workbench::profile::RunAsk::Edit)),
        (MENU_DETACH, _) => {
            if let Some(Some(m)) = view.node_projects.borrow().get(node as usize) {
                *view.detach.borrow_mut() = Some(m.clone());
            }
        }
        (MENU_SOURCE, _) => {
            if let Some(Some(src)) = view.srcs.borrow().get(node as usize) {
                view.opens.borrow_mut().push(src.clone());
            }
        }
        _ => {}
    }
}

/// The window's widgets: the filter, the note line and the tree.
pub(crate) fn content(tree: &mut WidgetTree, view: Rc<View>) -> WidgetId {
    let host = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        min_size: oxide_ui::kit::taffy::Size {
            width: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            height: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
        },
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::percent(1.0),
        },
        ..Default::default()
    }));
    let pad = |v: f32| LengthPercentage::length(v);
    let row = tree.add_child(
        host,
        Panel::new(Style {
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(8.0),
                right: pad(8.0),
                top: pad(2.0),
                bottom: pad(6.0),
            },
            ..Default::default()
        }),
    );
    let v = view.clone();
    tree.add_child(
        row,
        SearchField::new("Filter packages and targets").on_change(move |_, text| {
            *v.query.borrow_mut() = text.trim().to_string();
            v.dirty.set(true);
        }),
    );
    let note = tree.add_child(
        host,
        Label::new("Syncing…")
            .color(theme::TEXT_MUTED)
            .with_style(Style {
                flex_shrink: 0.0,
                margin: oxide_ui::kit::taffy::Rect {
                    left: oxide_ui::kit::taffy::LengthPercentageAuto::length(12.0),
                    right: oxide_ui::kit::taffy::LengthPercentageAuto::length(8.0),
                    top: oxide_ui::kit::taffy::LengthPercentageAuto::length(2.0),
                    bottom: oxide_ui::kit::taffy::LengthPercentageAuto::length(4.0),
                },
                ..Default::default()
            }),
    );
    let v = view.clone();
    let list = TreeView::new(FileTree {
        root: PathBuf::new(),
        nodes: vec![node("", 0, 0, true)],
        mounts: Vec::new(),
    })
    .on_open_node(move |cx, n| {
        // A target runs (D-619); ⌘ opens its source instead.
        let jump = cx.modifiers().super_key();
        if !jump && let Some(Some(r)) = v.node_runs.borrow().get(n as usize) {
            v.runs.borrow_mut().push(r.clone());
            return;
        }
        if let Some(Some(src)) = v.srcs.borrow().get(n as usize) {
            v.opens.borrow_mut().push(src.clone());
        }
    });
    // A right-click: the target's menu (D-640).
    let v = view.clone();
    let list = list.on_menu(move |cx, path, at| {
        let node = v.node_paths.borrow().iter().position(|p| *p == path);
        if let Some(n) = node {
            show_menu(cx, &v, n as u32, at);
        }
    });
    let mut list = list;
    list.set_hide_root(true);
    list.set_indent_guides(true);
    let list = tree.add_child(host, list);
    tree.set_hidden(list, true);
    view.tree.set(Some(list));
    view.note.set(Some(note));
    host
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

/// The tree for `packages` filtered by `query` (case-insensitive, a part
/// of a name): its nodes, icons, right-hand details, highlighted matches,
/// and each node's source file.
pub(crate) struct Rows {
    pub nodes: Vec<Node>,
    pub icons: Vec<Option<Icon>>,
    pub details: Vec<Option<Vec<String>>>,
    pub spans: Vec<Option<NodeSpans>>,
    pub srcs: Vec<Option<PathBuf>>,
    /// Each node's run (D-619): a target's.
    pub runs: Vec<Option<RunRequest>>,
    /// Each node's Cargo project (D-753).
    pub projects: Vec<Option<PathBuf>>,
}

/// Where `query` is in `name` (bytes), ignoring case.
fn found(name: &str, query: &str) -> Option<std::ops::Range<usize>> {
    if query.is_empty() {
        return None;
    }
    let (n, q) = (name.to_lowercase(), query.to_lowercase());
    // Lowercasing ASCII keeps byte offsets; other text: no highlight.
    let at = n.find(&q)?;
    Some(if n.len() == name.len() {
        at..at + q.len()
    } else {
        0..0
    })
}

pub(crate) fn rows(packages: &[Package], query: &str, root_name: &str) -> Rows {
    let mut r = Rows {
        nodes: vec![node(root_name, 0, 0, true)],
        icons: vec![None],
        details: vec![None],
        spans: vec![None],
        srcs: vec![None],
        runs: vec![None],
        projects: Vec::new(),
    };
    let hit = |name: &str| {
        found(name, query).map(|range| {
            let style = SpanStyle {
                color: MATCH.get(),
                bold: true,
                ..Default::default()
            };
            vec![(range, style)]
        })
    };
    for p in packages {
        let package_hit = hit(&p.name);
        let targets: Vec<_> = p
            .targets
            .iter()
            .filter(|t| {
                query.is_empty() || package_hit.is_some() || found(&t.name, query).is_some()
            })
            .collect();
        // Its dependencies, filtered as its targets are (D-291).
        let deps: Vec<_> = p
            .deps
            .iter()
            .filter(|d| {
                query.is_empty() || package_hit.is_some() || found(&d.name, query).is_some()
            })
            .collect();
        if !query.is_empty() && package_hit.is_none() && targets.is_empty() && deps.is_empty() {
            continue;
        }
        let id = r.nodes.len() as u32;
        r.nodes[0].children.push(id);
        r.nodes.push(node(&p.name, 0, 1, true));
        r.icons
            .push(Some(icon(include_bytes!("../../../icons/cargo.svg"))));
        r.details.push(Some(vec![p.version.clone()]));
        r.spans.push(package_hit);
        // Enter on a package opens its manifest (double-click opens it
        // in the tree).
        r.srcs
            .push((!p.manifest.as_os_str().is_empty()).then(|| p.manifest.clone()));
        r.runs.push(None);
        for t in targets {
            let tid = r.nodes.len() as u32;
            r.nodes[id as usize].children.push(tid);
            r.nodes.push(node(&t.name, id, 2, false));
            r.icons.push(Some(kind_icon(&t.kind)));
            r.details.push(Some(vec![kind_label(&t.kind).to_string()]));
            r.spans.push(hit(&t.name));
            r.srcs.push(Some(t.src.clone()));
            r.runs
                .push(crate::run::target_run(&p.name, &t.kind, &t.name));
        }
        // Dependencies, in a folder after the targets (D-291).
        if !deps.is_empty() {
            let fid = r.nodes.len() as u32;
            r.nodes[id as usize].children.push(fid);
            r.nodes.push(node("Dependencies", id, 2, true));
            r.icons.push(Some(oxide_ui::icons::folder().clone()));
            r.details.push(Some(vec![deps.len().to_string()]));
            r.spans.push(None);
            r.srcs.push(None);
            r.runs.push(None);
            for d in deps {
                let did = r.nodes.len() as u32;
                r.nodes[fid as usize].children.push(did);
                r.nodes.push(node(&d.name, fid, 3, false));
                r.icons
                    .push(Some(icon(include_bytes!("../../../icons/cargo.svg"))));
                r.details.push(Some(vec![dep_detail(d)]));
                r.spans.push(hit(&d.name));
                // A path dependency's manifest opens on Enter.
                r.srcs.push(d.path.as_ref().map(|p| p.join("Cargo.toml")));
                r.runs.push(None);
            }
        }
    }
    r
}

/// A dependency's detail: its locked version (else its requirement), then
/// how it's used if not as a normal one: `0.8.4`, `^1 · dev`,
/// `2.0.1 · build, optional`.
fn dep_detail(d: &crate::tooling::rust::Dependency) -> String {
    let version = d.version.clone().unwrap_or_else(|| match d.req.as_str() {
        "*" | "" if d.path.is_some() => "path".into(),
        req => req.into(),
    });
    let mut how: Vec<&str> = Vec::new();
    if !d.kind.is_empty() {
        how.push(&d.kind);
    }
    if d.optional {
        how.push("optional");
    }
    if how.is_empty() {
        version
    } else {
        format!("{version} \u{b7} {}", how.join(", "))
    }
}

/// Matched characters: IntelliJ's search highlight's orange.
const MATCH: oxide_ui::theme::Token = oxide_ui::theme::MATCH_TEXT;

/// A target kind's icon.
fn kind_icon(kind: &str) -> Icon {
    match kind {
        "bin" => icon(include_bytes!("../../../icons/targetBin.svg")),
        "test" => icon(include_bytes!("../../../icons/targetTest.svg")),
        "bench" => icon(include_bytes!("../../../icons/targetBench.svg")),
        "example" => icon(include_bytes!("../../../icons/targetExample.svg")),
        "custom-build" => oxide_ui::icons::tool_window_build().clone(),
        _ => icon(include_bytes!("../../../icons/targetLib.svg")),
    }
}

/// A target kind as the window labels it.
fn kind_label(kind: &str) -> &str {
    match kind {
        "bin" => "binary",
        "lib" | "rlib" | "dylib" | "cdylib" | "staticlib" => "library",
        "proc-macro" => "proc macro",
        "custom-build" => "build script",
        other => other,
    }
}

/// Bring the widgets up to date with the view, if it changed: the tree
/// rebuilt (filtered), packages left open as they were (everything open
/// while filtering), or the note.
pub(crate) fn sync(tree: &mut WidgetTree, view: &View) {
    if !view.dirty.replace(false) {
        return;
    }
    let (Some(list), Some(note)) = (view.tree.get(), view.note.get()) else {
        return;
    };
    let query = view.query.borrow().clone();
    // Several Cargo projects (D-753): each a node with its packages.
    let projects = view.projects.borrow();
    if !view.own_only.get() && !projects.is_empty() {
        let r = project_rows(&projects, &query);
        drop(projects);
        let empty = r.nodes.len() == 1;
        set_note(
            tree,
            note,
            (empty && !query.is_empty()).then_some("Nothing matches"),
        );
        tree.set_hidden(list, empty);
        show_rows(tree, view, list, r, &query);
        return;
    }
    if view.no_projects.get() {
        set_note(
            tree,
            note,
            Some(
                "No Cargo projects. Attach one with + above, or a Cargo.toml's Attach Cargo Project in the Project view.",
            ),
        );
        tree.set_hidden(list, true);
        return;
    }
    drop(projects);
    let packages = view.packages.borrow();
    let shown = match packages.as_ref() {
        None => Err("Syncing…".to_string()),
        Some(Err(e)) => Err(format!("Cargo sync failed: {e}")),
        Some(Ok(p)) => Ok(p),
    };
    let packages = match shown {
        Ok(p) => p,
        Err(text) => {
            set_note(tree, note, Some(&text));
            tree.set_hidden(list, true);
            return;
        }
    };
    let r = rows(packages, &query, &view.root_name.borrow());
    let empty = r.nodes.len() == 1;
    set_note(
        tree,
        note,
        match (empty, query.is_empty()) {
            (true, true) => Some("No packages in this workspace"),
            (true, false) => Some("Nothing matches"),
            _ => None,
        },
    );
    tree.set_hidden(list, empty);
    let own = view.manifests.borrow().first().cloned();
    let mut r = r;
    r.projects = vec![own; r.nodes.len()];

    show_rows(tree, view, list, r, &query);
}

/// Put `r` in the tree, keeping what was open (see [`sync`]).
fn show_rows(tree: &mut WidgetTree, view: &View, list: WidgetId, r: Rows, query: &str) {
    let Some(v) = tree.get_mut::<TreeView>(list) else {
        return;
    };
    // Packages stay open across syncs (`set_tree` keeps them by path).
    // A filter opens everything; clearing it opens again what was open
    // before it began.
    let mut before = view.open_before.borrow_mut();
    if !query.is_empty() && before.is_none() {
        *before = Some(
            (0..v.row_count())
                .filter(|&row| v.is_expanded(row))
                .filter_map(|row| v.node_name(v.node_at(row)).map(str::to_string))
                .collect(),
        );
    }
    let file_tree = FileTree {
        root: PathBuf::new(),
        nodes: r.nodes,
        mounts: Vec::new(),
    };
    *view.node_paths.borrow_mut() = (0..file_tree.nodes.len() as u32)
        .map(|n| PathBuf::new().join(file_tree.path(n)))
        .collect();
    v.set_tree(file_tree);
    v.set_node_icons(r.icons);
    v.set_node_details(r.details);
    v.set_node_spans(r.spans);
    if !query.is_empty() {
        v.expand_all();
    } else if let Some(open) = before.take() {
        v.collapse_all();
        for row in (0..v.row_count()).rev() {
            let n = v.node_at(row);
            if v.node_name(n)
                .is_some_and(|name| open.iter().any(|o| o == name))
            {
                v.set_expanded(row, true);
            }
        }
    }
    *view.srcs.borrow_mut() = r.srcs;
    *view.node_runs.borrow_mut() = r.runs;
    *view.node_projects.borrow_mut() = r.projects;
    tree.set_needs_layout();
}

/// The Cargo project of the tree's selected row (D-753), or the only one.
pub(crate) fn selected_project(tree: &mut WidgetTree, view: &View) -> Option<PathBuf> {
    if view.own_only.get() {
        return view.manifests.borrow().first().cloned();
    }
    let list = view.tree.get()?;
    let v = tree.get_mut_quiet::<TreeView>(list)?;
    let n = v.selected_node();
    view.node_projects
        .borrow()
        .get(n as usize)
        .cloned()
        .flatten()
}

impl View {
    /// Whether `node` is a Cargo project's own row (D-753).
    fn project_nodes(&self, node: u32) -> bool {
        !self.own_only.get()
            && self
                .node_paths
                .borrow()
                .get(node as usize)
                .is_some_and(|p| p.components().count() == 1)
            && self
                .node_projects
                .borrow()
                .get(node as usize)
                .is_some_and(Option::is_some)
    }
}

/// The rows for several Cargo projects (D-753): each project a node (a
/// failed one says why), its packages under it as [`rows`] has them.
pub(crate) fn project_rows(projects: &[CargoProject], query: &str) -> Rows {
    let mut r = Rows {
        nodes: vec![node("", 0, 0, true)],
        icons: vec![None],
        details: vec![None],
        spans: vec![None],
        srcs: vec![None],
        runs: vec![None],
        projects: vec![None],
    };
    for (name, manifest, packages) in projects {
        let pid = r.nodes.len() as u32;
        r.nodes[0].children.push(pid);
        r.nodes.push(node(name, 0, 1, true));
        r.icons
            .push(Some(icon(include_bytes!("../../../icons/cargo.svg"))));
        r.details.push(Some(vec![match packages {
            Ok(_) => String::new(),
            Err(e) => format!("sync failed: {e}"),
        }]));
        r.spans.push(None);
        r.srcs.push(Some(manifest.clone()));
        r.runs.push(None);
        r.projects.push(Some(manifest.clone()));
        let Ok(packages) = packages else { continue };
        let sub = rows(packages, query, name);
        // Its packages and what's under them, one level down.
        let base = r.nodes.len() as u32;
        for (i, mut n) in sub.nodes.into_iter().enumerate().skip(1) {
            n.depth += 1;
            n.parent = if n.parent == 0 {
                pid
            } else {
                n.parent - 1 + base
            };
            n.children = n.children.iter().map(|c| c - 1 + base).collect();
            if n.parent == pid {
                r.nodes[pid as usize].children.push(base + i as u32 - 1);
            }
            r.nodes.push(n);
        }
        r.icons.extend(sub.icons.into_iter().skip(1));
        r.details.extend(sub.details.into_iter().skip(1));
        r.spans.extend(sub.spans.into_iter().skip(1));
        r.srcs.extend(sub.srcs.into_iter().skip(1));
        r.runs.extend(sub.runs.into_iter().skip(1));
        let added = r.nodes.len() - r.projects.len();
        r.projects
            .extend(std::iter::repeat_n(Some(manifest.clone()), added));
    }
    r
}

fn set_note(tree: &mut WidgetTree, note: WidgetId, text: Option<&str>) {
    tree.set_hidden(note, text.is_none());
    if let (Some(t), Some(l)) = (text, tree.get_mut::<Label>(note))
        && l.text() != t
    {
        l.set_text(t);
    }
    tree.set_needs_layout();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tooling::rust::Target;

    /// Several Cargo projects (D-753): each a node, its packages and
    /// their targets one level down, each row knowing its project; a
    /// failed one says why.
    #[test]
    fn projects_group_their_packages() {
        let projects = vec![
            (
                "w".to_string(),
                PathBuf::from("/w/Cargo.toml"),
                Ok(packages()),
            ),
            (
                "tools/gen".to_string(),
                PathBuf::from("/w/tools/gen/Cargo.toml"),
                Err("cargo metadata failed".to_string()),
            ),
        ];
        let r = project_rows(&projects, "");
        let tree = FileTree {
            root: PathBuf::new(),
            nodes: r.nodes.clone(),
            mounts: Vec::new(),
        };
        let paths: Vec<String> = (1..r.nodes.len() as u32).map(|n| tree.path(n)).collect();
        assert_eq!(paths[0], "w");
        assert!(paths.contains(&"w/app".to_string()));
        assert!(paths.contains(&"w/app/smoke".to_string()));
        assert!(paths.contains(&"w/core/parse_speed".to_string()));
        assert_eq!(paths.last().unwrap(), "tools/gen");
        let gen_node = r.nodes.len() - 1;
        assert_eq!(
            r.details[gen_node],
            Some(vec!["sync failed: cargo metadata failed".to_string()])
        );
        assert_eq!(r.nodes[gen_node].depth, 1);
        assert_eq!(r.nodes.len(), r.projects.len());
        let app = paths.iter().position(|p| p == "w/app").unwrap() + 1;
        assert_eq!(r.nodes[app].depth, 2);
        assert_eq!(r.projects[app], Some(PathBuf::from("/w/Cargo.toml")));
        assert_eq!(
            r.projects[gen_node],
            Some(PathBuf::from("/w/tools/gen/Cargo.toml"))
        );
        // Children and parents agree.
        for (i, n) in r.nodes.iter().enumerate().skip(1) {
            assert!(r.nodes[n.parent as usize].children.contains(&(i as u32)));
        }
    }

    fn packages() -> Vec<Package> {
        let t = |kind: &str, name: &str| Target {
            kind: kind.into(),
            name: name.into(),
            src: format!("/w/{name}.rs").into(),
            required_features: Vec::new(),
        };
        vec![
            Package {
                name: "app".into(),
                version: "1.2.0".into(),
                manifest: "/w/app/Cargo.toml".into(),
                targets: vec![t("bin", "app"), t("test", "smoke")],
                deps: vec![
                    dep("serde", "^1", "", Some("1.0.219")),
                    dep("core", "*", "", None),
                    dep("insta", "^1.40", "dev", None),
                ],
                features: Vec::new(),
            },
            Package {
                name: "core".into(),
                version: "0.3.1".into(),
                manifest: PathBuf::new(),
                targets: vec![t("lib", "core"), t("bench", "parse_speed")],
                deps: Vec::new(),
                features: Vec::new(),
            },
        ]
    }

    fn dep(
        name: &str,
        req: &str,
        kind: &str,
        version: Option<&str>,
    ) -> crate::tooling::rust::Dependency {
        crate::tooling::rust::Dependency {
            name: name.into(),
            req: req.into(),
            kind: kind.into(),
            optional: false,
            path: (name == "core").then(|| PathBuf::from("/w/core")),
            version: version.map(str::to_string),
        }
    }

    fn names(r: &Rows) -> Vec<String> {
        r.nodes.iter().skip(1).map(|n| n.name.to_string()).collect()
    }

    /// A target's context menu (D-640): its paths found by the tree's
    /// rows, and each choice asked for.
    #[test]
    fn a_targets_menu_runs_debugs_edits_and_jumps() {
        let mut tree = WidgetTree::new();
        let view: Rc<View> = Rc::default();
        let host = content(&mut tree, view.clone());
        tree.set_root(host);
        *view.packages.borrow_mut() = Some(Ok(packages()));
        view.dirty.set(true);
        sync(&mut tree, &view);
        let paths = view.node_paths.borrow().clone();
        let smoke = paths
            .iter()
            .position(|p| p.ends_with("smoke"))
            .expect("the binary's row") as u32;
        assert!(view.node_runs.borrow()[smoke as usize].is_some());
        use oxide_workbench::profile::RunAsk;
        for (row, want) in [
            (MENU_RUN, None),
            (MENU_DEBUG, Some(RunAsk::Debug)),
            (MENU_EDIT, Some(RunAsk::Edit)),
            (MENU_SOURCE, None),
        ] {
            let overlay = tree.show_overlay(
                Panel::new(Style::default()),
                oxide_render::Rect::new(0.0, 0.0, 1.0, 1.0),
                Default::default(),
            );
            let chosen: Rc<Cell<Option<usize>>> = Rc::default();
            *view.menu.borrow_mut() = Some((overlay, chosen.clone(), smoke));
            poll_menu(&mut tree, &view);
            assert!(view.menu.borrow().is_some(), "open until chosen");
            chosen.set(Some(row));
            poll_menu(&mut tree, &view);
            assert!(view.menu.borrow().is_none() && !tree.is_overlay(overlay));
            match want {
                Some(ask) => assert_eq!(view.asks.borrow_mut().pop().map(|a| a.1), Some(ask)),
                None if row == MENU_RUN => assert_eq!(view.runs.borrow_mut().len(), 1),
                None => assert_eq!(
                    view.opens.borrow().as_slice(),
                    [PathBuf::from("/w/smoke.rs")]
                ),
            }
        }
    }

    /// The whole workspace unfiltered: each package (its version on the
    /// right), then its targets (their kind); each target's source kept.
    #[test]
    fn every_package_and_target_unfiltered() {
        let r = rows(&packages(), "", "w");
        assert_eq!(
            names(&r),
            [
                "app",
                "app",
                "smoke",
                "Dependencies",
                "serde",
                "core",
                "insta",
                "core",
                "core",
                "parse_speed"
            ]
        );
        let detail = |i: usize| r.details[i].as_ref().map(|d| d[0].as_str());
        assert_eq!(detail(1), Some("1.2.0"));
        assert_eq!(detail(2), Some("binary"));
        assert_eq!(detail(10), Some("bench"));
        // Dependencies (D-291): how many; each locked version, else its
        // requirement ("path" for a path one), and how it's used.
        assert_eq!(detail(4), Some("3"));
        assert_eq!(detail(5), Some("1.0.219"));
        assert_eq!(detail(6), Some("path"));
        assert_eq!(detail(7), Some("^1.40 \u{b7} dev"));
        assert_eq!(r.nodes[4].children, [5, 6, 7]);
        assert_eq!(r.srcs[3], Some("/w/smoke.rs".into()));
        assert_eq!(r.srcs[1], Some("/w/app/Cargo.toml".into()), "its manifest");
        assert_eq!(
            r.srcs[6],
            Some("/w/core/Cargo.toml".into()),
            "a path dependency's"
        );
        assert_eq!(r.srcs[5], None, "a registry one has none here");
        assert_eq!(r.srcs[8], None, "no manifest known");
        assert!(
            rows(&packages()[1..], "", "w")
                .nodes
                .iter()
                .all(|n| &*n.name != "Dependencies"),
            "no folder without dependencies"
        );
        assert!(r.spans.iter().all(Option::is_none));
    }

    /// Filtering keeps a package whose name matches (all its targets), or
    /// one with matching targets (only those); case doesn't matter; the
    /// match is highlighted.
    #[test]
    fn the_filter_keeps_matches_and_their_packages() {
        let r = rows(&packages(), "SMOKE", "w");
        assert_eq!(names(&r), ["app", "smoke"]);
        assert_eq!(r.spans[2].as_ref().unwrap()[0].0, 0..5);
        assert!(r.spans[1].is_none(), "the package didn't match");
        // A dependency matches too: its package and the folder stay.
        let r = rows(&packages(), "cor", "w");
        assert_eq!(
            names(&r),
            ["app", "Dependencies", "core", "core", "core", "parse_speed"]
        );
        let r = rows(&packages(), "serde", "w");
        assert_eq!(names(&r), ["app", "Dependencies", "serde"]);
        let r = rows(&packages(), "nothing", "w");
        assert_eq!(r.nodes.len(), 1);
    }

    /// The tree follows the view: a filter opens everything, clearing it
    /// opens again just what was open before; nothing matching shows a
    /// note instead.
    #[test]
    fn clearing_the_filter_restores_what_was_open() {
        let mut tree = WidgetTree::new();
        let view = Rc::new(View::default());
        let host = content(&mut tree, view.clone());
        tree.set_root(host);
        *view.packages.borrow_mut() = Some(Ok(packages()));
        view.dirty.set(true);
        sync(&mut tree, &view);
        let list = view.tree.get().unwrap();
        let open = |tree: &mut WidgetTree| {
            let v = tree.get_mut_quiet::<TreeView>(list).unwrap();
            (0..v.row_count())
                .filter(|&r| v.is_expanded(r))
                .filter_map(|r| v.node_name(v.node_at(r)).map(str::to_string))
                .collect::<Vec<_>>()
        };
        assert!(open(&mut tree).is_empty(), "packages start closed");
        tree.get_mut::<TreeView>(list)
            .unwrap()
            .set_expanded(1, true);
        assert_eq!(open(&mut tree), ["core"]);
        *view.query.borrow_mut() = "s".into();
        view.dirty.set(true);
        sync(&mut tree, &view);
        assert_eq!(
            open(&mut tree),
            ["app", "Dependencies", "core"],
            "all open while filtering"
        );
        *view.query.borrow_mut() = "zzz".into();
        view.dirty.set(true);
        sync(&mut tree, &view);
        assert!(tree.is_hidden(list));
        let note = view.note.get().unwrap();
        assert!(!tree.is_hidden(note));
        assert_eq!(
            tree.get_mut_quiet::<Label>(note).unwrap().text(),
            "Nothing matches"
        );
        view.query.borrow_mut().clear();
        view.dirty.set(true);
        sync(&mut tree, &view);
        assert!(tree.is_hidden(note) && !tree.is_hidden(list));
        assert_eq!(open(&mut tree), ["core"], "as before the filter");
        // Enter on a target runs it (D-619): a bench target benches.
        tree.set_focus(Some(list));
        tree.get_mut::<TreeView>(list).unwrap().select(5);
        tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
        assert!(view.opens.borrow().is_empty());
        let runs = view.runs.borrow();
        assert_eq!(runs.len(), 1);
        assert_eq!(
            runs[0].values["args"],
            "bench --package core --bench parse_speed"
        );
    }
}
