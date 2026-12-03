//! The Maven tool window (D-465), as IntelliJ's: a filter over a tree of
//! the build's modules (their packaging and Java release), each module's
//! lifecycle phases, its plugins and their goals, and its dependencies
//! (scope on the right). Double-clicking a phase or goal (or Enter) runs it
//! on that module; a module, or a module it depends on, opens its POM.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::{Icon, SpanStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, SearchField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, NodeSpans, TreeView};

use crate::tooling::maven::{LIFECYCLE, MavenProject, goal_args, icon};

/// What the window shows and what it's been asked, shared by its widgets
/// and the sync (`MavenSync::poll` rebuilds the tree when it's `dirty`).
#[derive(Default)]
pub(crate) struct View {
    pub tree: Cell<Option<WidgetId>>,
    /// A line over the tree: syncing, a failure, no matches.
    pub note: Cell<Option<WidgetId>>,
    pub query: RefCell<String>,
    /// The last sync's projects, or why it failed; `None` before one ends.
    pub projects: RefCell<Option<Result<Vec<MavenProject>, String>>>,
    /// The build's folder (the tree's hidden root).
    pub root: RefCell<PathBuf>,
    pub dirty: Cell<bool>,
    /// Each node's file: a module's POM.
    pub srcs: RefCell<Vec<Option<PathBuf>>>,
    /// Each node's run (its name and arguments), if it's a phase or goal.
    pub goals: RefCell<Vec<Option<(String, String)>>>,
    /// Files asked for, for the workbench to open.
    pub opens: RefCell<Vec<PathBuf>>,
    /// Phases and goals asked to run: their names and arguments.
    pub runs: RefCell<Vec<(String, String)>>,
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
        SearchField::new("Filter modules, goals and dependencies").on_change(move |_, text| {
            *v.query.borrow_mut() = text.trim().to_string();
            v.dirty.set(true);
        }),
    );
    let note = tree.add_child(
        host,
        Label::new("Reading the POMs…")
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
        // A phase or goal runs (as IntelliJ's Maven window does); a module
        // or a module dependency opens its POM.
        if let Some(Some(goal)) = v.goals.borrow().get(n as usize) {
            v.runs.borrow_mut().push(goal.clone());
        } else if let Some(Some(src)) = v.srcs.borrow().get(n as usize) {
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
/// and each node's file and run.
pub(crate) struct Rows {
    pub nodes: Vec<Node>,
    pub icons: Vec<Option<Icon>>,
    pub details: Vec<Option<Vec<String>>>,
    pub spans: Vec<Option<NodeSpans>>,
    pub srcs: Vec<Option<PathBuf>>,
    /// Each node's run, for a phase or goal: `core [test]`, `test -pl core -am`.
    pub goals: Vec<Option<(String, String)>>,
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
        self.goals.push(None);
        id
    }
}

/// A module's detail: its packaging and Java release: `jar · java 17`.
fn project_detail(p: &MavenProject) -> String {
    match &p.java {
        Some(v) => format!("{} \u{b7} java {v}", p.packaging),
        None => p.packaging.clone(),
    }
}

/// A module's label: its `<name>`, else its artifact.
fn project_label(p: &MavenProject) -> String {
    p.name.clone().unwrap_or_else(|| p.artifact.clone())
}

pub(crate) fn rows(projects: &[MavenProject], query: &str, root: &std::path::Path) -> Rows {
    let root_name = root.file_name().map_or_else(
        || root.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let mut r = Rows {
        nodes: vec![node(&root_name, 0, 0, true)],
        icons: vec![None],
        details: vec![None],
        spans: vec![None],
        srcs: vec![None],
        goals: vec![None],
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
    let folder = || oxide_ui::icons::folder().clone();
    for p in projects {
        let label = project_label(p);
        let project_hit = hit(&label);
        let shows =
            |name: &str| query.is_empty() || project_hit.is_some() || found(name, query).is_some();
        let phases: Vec<&str> = LIFECYCLE.iter().copied().filter(|g| shows(g)).collect();
        // A plugin shows with the goals that match (all, if it does).
        let plugins: Vec<(&crate::tooling::maven::Plugin, Vec<&String>)> = p
            .plugins
            .iter()
            .filter_map(|pl| {
                let all = shows(&pl.prefix);
                let goals: Vec<&String> = pl
                    .goals
                    .iter()
                    .filter(|g| all || shows(&format!("{}:{g}", pl.prefix)))
                    .collect();
                (all || !goals.is_empty()).then_some((pl, goals))
            })
            .collect();
        let deps: Vec<_> = p
            .dependencies
            .iter()
            .filter(|d| shows(&d.label()))
            .collect();
        if !query.is_empty()
            && project_hit.is_none()
            && phases.is_empty()
            && plugins.is_empty()
            && deps.is_empty()
        {
            continue;
        }
        let id = r.push(
            0,
            node(&label, 0, 1, true),
            icon(include_bytes!("../../../icons/maven.svg")),
            project_detail(p),
            project_hit,
            Some(p.pom()),
        );
        let run = |goal: &str| (format!("{} [{goal}]", p.artifact), goal_args(root, p, goal));
        if !phases.is_empty() {
            let lid = r.push(
                id,
                node("Lifecycle", id, 2, true),
                folder(),
                String::new(),
                None,
                None,
            );
            for g in phases {
                let n = r.push(
                    lid,
                    node(g, lid, 3, false),
                    oxide_ui::icons::run_run().clone(),
                    String::new(),
                    hit(g),
                    None,
                );
                r.goals[n as usize] = Some(run(g));
            }
        }
        if !plugins.is_empty() {
            let pid = r.push(
                id,
                node("Plugins", id, 2, true),
                folder(),
                String::new(),
                None,
                None,
            );
            for (pl, goals) in plugins {
                let n = r.push(
                    pid,
                    node(&pl.prefix, pid, 3, true),
                    oxide_ui::icons::module().clone(),
                    pl.version.clone().unwrap_or_default(),
                    hit(&pl.prefix),
                    None,
                );
                for g in goals {
                    let full = format!("{}:{g}", pl.prefix);
                    let gid = r.push(
                        n,
                        node(&full, n, 4, false),
                        oxide_ui::icons::run_run().clone(),
                        String::new(),
                        hit(&full),
                        None,
                    );
                    r.goals[gid as usize] = Some(run(&full));
                }
            }
        }
        if !deps.is_empty() {
            let did = r.push(
                id,
                node("Dependencies", id, 2, true),
                folder(),
                deps.len().to_string(),
                None,
                None,
            );
            for d in deps {
                let label = d.label();
                // A module of this build opens its POM.
                let target = projects
                    .iter()
                    .find(|q| q.group == d.group && q.artifact == d.artifact)
                    .map(MavenProject::pom);
                let spans = hit(&label);
                r.push(
                    did,
                    node(&label, did, 3, false),
                    oxide_ui::icons::module().clone(),
                    d.scope.clone(),
                    spans,
                    target,
                );
            }
        }
    }
    r
}

/// Matched characters: IntelliJ's search highlight's orange.
const MATCH: oxide_ui::theme::Token = oxide_ui::theme::MATCH_TEXT;

/// Bring the widgets up to date with the view, if it changed.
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
        None => Err("Reading the POMs…".to_string()),
        Some(Err(e)) => Err(format!("Maven reload failed: {e}")),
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
    let r = rows(projects, &query, &view.root.borrow());
    let empty = r.nodes.len() == 1;
    set_note(
        tree,
        note,
        match (empty, query.is_empty()) {
            (true, true) => Some("No modules in this build"),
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
    *view.goals.borrow_mut() = r.goals;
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
