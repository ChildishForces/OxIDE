//! The .NET tool window (D-459), in the Cargo window's way (D-290): a
//! filter over a tree of the solution's projects (what each is, its
//! framework), each project's NuGet packages (versions) and the projects
//! it references. Typing in the filter keeps what contains it, matches
//! highlighted. Enter or a double-click opens a project's `.csproj` (a
//! reference's too).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::{Icon, SpanStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, SearchField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, NodeSpans, TreeView};

use crate::tooling::dotnet::{Project, icon};

/// What the window shows and what it's been asked, shared by its widgets
/// and the sync (`DotnetSync::poll` rebuilds the tree when it's `dirty`).
#[derive(Default)]
pub(crate) struct View {
    pub tree: Cell<Option<WidgetId>>,
    /// A line over the tree: syncing, a failure, no matches.
    pub note: Cell<Option<WidgetId>>,
    pub query: RefCell<String>,
    /// The last sync's projects, or why it failed; `None` before one ends.
    pub projects: RefCell<Option<Result<Vec<Project>, String>>>,
    /// The project's folder name (the tree's hidden root).
    pub root_name: RefCell<String>,
    pub dirty: Cell<bool>,
    /// Each node's file: a project's `.csproj`.
    pub srcs: RefCell<Vec<Option<PathBuf>>>,
    /// Files asked for, for the workbench to open.
    pub opens: RefCell<Vec<PathBuf>>,
    /// What was open when a filter began, to open again when it's cleared.
    pub open_before: RefCell<Option<Vec<String>>>,
}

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
        SearchField::new("Filter projects and packages").on_change(move |_, text| {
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

/// The tree for `projects` filtered by `query` (case-insensitive, a part
/// of a name): its nodes, icons, right-hand details, highlighted matches,
/// and each node's file.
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

/// A project's detail: what it is and its framework(s):
/// `program · net11.0`, `tests · net11.0`, `library · net8.0;net10.0`.
fn project_detail(p: &Project) -> String {
    if p.frameworks.is_empty() {
        p.kind.to_string()
    } else {
        format!("{} \u{b7} {}", p.kind, p.frameworks)
    }
}

/// A project's icon by what it is.
fn project_icon(p: &Project) -> Icon {
    match p.kind {
        "program" => oxide_ui::icons::run_run().clone(),
        "tests" => oxide_ui::icons::test_root().clone(),
        _ => icon(include_bytes!("../../../icons/project.svg")),
    }
}

pub(crate) fn rows(projects: &[Project], query: &str, root_name: &str) -> Rows {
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
    // A referenced project's name, from the solution's (else its file's).
    let name_of = |path: &PathBuf| {
        projects
            .iter()
            .find(|p| p.path == *path)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| {
                path.file_stem()
                    .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
            })
    };
    for p in projects {
        let project_hit = hit(&p.name);
        let shows =
            |name: &str| query.is_empty() || project_hit.is_some() || found(name, query).is_some();
        let packages: Vec<_> = p.packages.iter().filter(|k| shows(&k.name)).collect();
        let references: Vec<(String, &PathBuf)> = p
            .references
            .iter()
            .map(|r| (name_of(r), r))
            .filter(|(n, _)| shows(n))
            .collect();
        if !query.is_empty()
            && project_hit.is_none()
            && packages.is_empty()
            && references.is_empty()
        {
            continue;
        }
        let id = r.push(
            0,
            node(&p.name, 0, 1, true),
            project_icon(p),
            project_detail(p),
            project_hit,
            Some(p.path.clone()),
        );
        if !packages.is_empty() {
            let fid = r.push(
                id,
                node("Packages", id, 2, true),
                oxide_ui::icons::folder().clone(),
                packages.len().to_string(),
                None,
                None,
            );
            for k in packages {
                r.push(
                    fid,
                    node(&k.name, fid, 3, false),
                    oxide_ui::icons::module().clone(),
                    k.version.clone(),
                    hit(&k.name),
                    None,
                );
            }
        }
        if !references.is_empty() {
            let fid = r.push(
                id,
                node("Projects", id, 2, true),
                oxide_ui::icons::folder().clone(),
                references.len().to_string(),
                None,
                None,
            );
            for (name, path) in references {
                let spans = hit(&name);
                r.push(
                    fid,
                    node(&name, fid, 3, false),
                    icon(include_bytes!("../../../icons/project.svg")),
                    String::new(),
                    spans,
                    Some(path.clone()),
                );
            }
        }
    }
    r
}

/// Matched characters: IntelliJ's search highlight's orange.
const MATCH: oxide_ui::theme::Token = oxide_ui::theme::MATCH_TEXT;

pub(crate) fn sync(tree: &mut WidgetTree, view: &View) {
    if !view.dirty.replace(false) {
        return;
    }
    let (Some(list), Some(note)) = (view.tree.get(), view.note.get()) else {
        return;
    };
    let query = view.query.borrow().clone();
    let projects = view.projects.borrow();
    let shown = match projects.as_ref() {
        None => Err("Syncing…".to_string()),
        Some(Err(e)) => Err(format!(".NET sync failed: {e}")),
        Some(Ok(p)) => Ok(p),
    };
    let projects = match shown {
        Ok(p) => p,
        Err(text) => {
            set_note(tree, note, Some(&text));
            tree.set_hidden(list, true);
            return;
        }
    };
    let r = rows(projects, &query, &view.root_name.borrow());
    let empty = r.nodes.len() == 1;
    set_note(
        tree,
        note,
        match (empty, query.is_empty()) {
            (true, true) => Some("No projects in this solution"),
            (true, false) => Some("Nothing matches"),
            _ => None,
        },
    );
    tree.set_hidden(list, empty);
    let Some(v) = tree.get_mut::<TreeView>(list) else {
        return;
    };
    // Projects stay open across syncs (`set_tree` keeps them by path).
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
