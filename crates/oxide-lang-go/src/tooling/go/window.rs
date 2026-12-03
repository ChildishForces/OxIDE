//! The Go Modules tool window (D-418), in the Cargo window's way (D-290):
//! a filter over a tree of the project's modules (their Go versions), each
//! module's packages (commands marked, and which have tests) and its
//! requirements (versions; indirect ones and replacements said). Typing in
//! the filter keeps what contains it, matches highlighted. Enter or a
//! double-click opens a package's first file, a module's `go.mod`.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::{Icon, SpanStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, SearchField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, NodeSpans, TreeView};

use crate::tooling::go::{Module, Package, Require};

/// What the window shows and what it's been asked, shared by its widgets
/// and the sync (`GoSync::poll` rebuilds the tree when it's `dirty`).
#[derive(Default)]
pub(crate) struct View {
    pub tree: Cell<Option<WidgetId>>,
    /// A line over the tree: syncing, a failure, no matches.
    pub note: Cell<Option<WidgetId>>,
    pub query: RefCell<String>,
    /// The last sync's modules, or why it failed; `None` before one ends.
    pub modules: RefCell<Option<Result<Vec<Module>, String>>>,
    /// The project's folder name (the tree's hidden root).
    pub root_name: RefCell<String>,
    pub dirty: Cell<bool>,
    /// Each node's file: a package's first file, a module's `go.mod`.
    pub srcs: RefCell<Vec<Option<PathBuf>>>,
    /// Files asked for, for the workbench to open.
    pub opens: RefCell<Vec<PathBuf>>,
    /// What was open when a filter began, to open again when it's cleared.
    pub open_before: RefCell<Option<Vec<String>>>,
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
        SearchField::new("Filter modules, packages and dependencies").on_change(move |_, text| {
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
    let mut list = TreeView::new(FileTree {
        root: PathBuf::new(),
        nodes: vec![node("", 0, 0, true)],
        mounts: Vec::new(),
    })
    .on_open_node(move |_, n| {
        if let Some(Some(src)) = v.srcs.borrow().get(n as usize) {
            v.opens.borrow_mut().push(src.clone());
        }
    });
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

/// The tree for `modules` filtered by `query` (case-insensitive, a part of
/// a name): its nodes, icons, right-hand details, highlighted matches, and
/// each node's file.
pub(crate) struct Rows {
    pub nodes: Vec<Node>,
    pub icons: Vec<Option<Icon>>,
    pub details: Vec<Option<Vec<String>>>,
    pub spans: Vec<Option<NodeSpans>>,
    pub srcs: Vec<Option<PathBuf>>,
}

impl Rows {
    /// A node under `parent`; its id.
    fn push(
        &mut self,
        parent: u32,
        n: Node,
        icon: Icon,
        detail: String,
        spans: Option<NodeSpans>,
        src: Option<PathBuf>,
    ) -> u32 {
        let id = self.nodes.len() as u32;
        self.nodes[parent as usize].children.push(id);
        self.nodes.push(n);
        self.icons.push(Some(icon));
        self.details
            .push((!detail.is_empty()).then(|| vec![detail]));
        self.spans.push(spans);
        self.srcs.push(src);
        id
    }
}

/// A package's name in the tree: its import path within its module (the
/// module's own package by the module path's last part).
pub(crate) fn package_label(m: &Module, p: &Package) -> String {
    match p.import_path.strip_prefix(&m.path) {
        Some("") => m.path.rsplit('/').next().unwrap_or(&m.path).to_string(),
        Some(rest) if rest.starts_with('/') => rest[1..].to_string(),
        _ => p.import_path.clone(),
    }
}

/// What a package is: a command or a package (under a name other than its
/// folder's, it says so), whether it has tests, or why it didn't load.
fn package_detail(label: &str, p: &Package) -> String {
    if let Some(e) = &p.error {
        let first = e.lines().next().unwrap_or(e);
        return format!("error: {first}");
    }
    let last = label.rsplit('/').next().unwrap_or(label);
    let what = match p.name.as_str() {
        "main" => "command".to_string(),
        name if name.is_empty() || name == last => "package".to_string(),
        name => format!("package {name}"),
    };
    if p.tests {
        format!("{what} \u{b7} tests")
    } else {
        what
    }
}

/// A requirement's detail: its version, then `indirect` and what replaces
/// it, if anything: `v1.6.0`, `v0.3.0 · indirect`, `v1.0.0 → ../fork`.
fn require_detail(r: &Require) -> String {
    let mut s = r.version.clone();
    if r.indirect {
        s.push_str(" \u{b7} indirect");
    }
    if let Some(new) = &r.replace {
        s.push_str(" \u{2192} ");
        s.push_str(new);
    }
    s
}

pub(crate) fn rows(modules: &[Module], query: &str, root_name: &str) -> Rows {
    let mut r = Rows {
        nodes: vec![node(root_name, 0, 0, true)],
        icons: vec![None],
        details: vec![None],
        spans: vec![None],
        srcs: vec![None],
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
    for m in modules {
        let module_hit = hit(&m.path);
        let shows =
            |name: &str| query.is_empty() || module_hit.is_some() || found(name, query).is_some();
        let packages: Vec<_> = m
            .packages
            .iter()
            .map(|p| (package_label(m, p), p))
            .filter(|(label, _)| shows(label))
            .collect();
        let requires: Vec<_> = m.requires.iter().filter(|d| shows(&d.path)).collect();
        if !query.is_empty() && module_hit.is_none() && packages.is_empty() && requires.is_empty() {
            continue;
        }
        let detail = if m.go.is_empty() {
            String::new()
        } else {
            format!("go {}", m.go)
        };
        let id = r.push(
            0,
            node(&m.path, 0, 1, true),
            oxide_ui::icons::module().clone(),
            detail,
            module_hit,
            Some(m.dir.join("go.mod")),
        );
        for (label, p) in packages {
            let icon = if p.name == "main" {
                oxide_ui::icons::run_run().clone()
            } else {
                oxide_ui::icons::folder().clone()
            };
            let detail = package_detail(&label, p);
            let spans = hit(&label);
            r.push(
                id,
                node(&label, id, 2, false),
                icon,
                detail,
                spans,
                p.file.clone(),
            );
        }
        if !requires.is_empty() {
            let fid = r.push(
                id,
                node("Dependencies", id, 2, true),
                oxide_ui::icons::folder().clone(),
                requires.len().to_string(),
                None,
                None,
            );
            for d in requires {
                r.push(
                    fid,
                    node(&d.path, fid, 3, false),
                    oxide_ui::icons::module().clone(),
                    require_detail(d),
                    hit(&d.path),
                    None,
                );
            }
        }
    }
    r
}

/// Matched characters: IntelliJ's search highlight's orange.
const MATCH: oxide_ui::theme::Token = oxide_ui::theme::MATCH_TEXT;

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
    let modules = view.modules.borrow();
    let shown = match modules.as_ref() {
        None => Err("Syncing…".to_string()),
        Some(Err(e)) => Err(format!("Go sync failed: {e}")),
        Some(Ok(p)) => Ok(p),
    };
    let modules = match shown {
        Ok(p) => p,
        Err(text) => {
            set_note(tree, note, Some(&text));
            tree.set_hidden(list, true);
            return;
        }
    };
    let r = rows(modules, &query, &view.root_name.borrow());
    let empty = r.nodes.len() == 1;
    set_note(
        tree,
        note,
        match (empty, query.is_empty()) {
            (true, true) => Some("No modules in this project"),
            (true, false) => Some("Nothing matches"),
            _ => None,
        },
    );
    tree.set_hidden(list, empty);
    let Some(v) = tree.get_mut::<TreeView>(list) else {
        return;
    };
    // Modules stay open across syncs (`set_tree` keeps them by path).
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
    v.set_tree(FileTree {
        root: PathBuf::new(),
        nodes: r.nodes,
        mounts: Vec::new(),
    });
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
    tree.set_needs_layout();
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
mod tests;
