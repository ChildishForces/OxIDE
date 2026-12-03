//! The Gradle tool window (D-464), as IntelliJ's: a filter over a tree of
//! the build's projects (their plugins and Java toolchain), each project's
//! tasks by group, its declared dependencies (configuration on the right)
//! and its source sets' folders. Double-clicking a task (or Enter) runs it;
//! a project, or a project it depends on, opens its build script.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::{Icon, SpanStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, SearchField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, NodeSpans, TreeView};

use crate::tooling::gradle::{GradleProject, icon};

/// What the window shows and what it's been asked, shared by its widgets
/// and the sync (`GradleSync::poll` rebuilds the tree when it's `dirty`).
#[derive(Default)]
pub(crate) struct View {
    pub tree: Cell<Option<WidgetId>>,
    /// A line over the tree: syncing, a failure, no matches.
    pub note: Cell<Option<WidgetId>>,
    pub query: RefCell<String>,
    /// The last sync's projects, or why it failed; `None` before one ends.
    pub projects: RefCell<Option<Result<Vec<GradleProject>, String>>>,
    /// The build's folder name (the tree's hidden root).
    pub root_name: RefCell<String>,
    pub dirty: Cell<bool>,
    /// Each node's file: a project's build script.
    pub srcs: RefCell<Vec<Option<PathBuf>>>,
    /// Each node's task path, if it's a task.
    pub tasks: RefCell<Vec<Option<String>>>,
    /// Files asked for, for the workbench to open.
    pub opens: RefCell<Vec<PathBuf>>,
    /// Tasks asked to run.
    pub runs: RefCell<Vec<String>>,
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
        SearchField::new("Filter projects, tasks and dependencies").on_change(move |_, text| {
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
        // A task runs (as IntelliJ's Gradle window does); a project or a
        // project dependency opens its build script.
        if let Some(Some(task)) = v.tasks.borrow().get(n as usize) {
            v.runs.borrow_mut().push(task.clone());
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
/// and each node's file.
pub(crate) struct Rows {
    pub nodes: Vec<Node>,
    pub icons: Vec<Option<Icon>>,
    pub details: Vec<Option<Vec<String>>>,
    pub spans: Vec<Option<NodeSpans>>,
    pub srcs: Vec<Option<PathBuf>>,
    /// Each node's task path, for a task (`:app:test`).
    pub tasks: Vec<Option<String>>,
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
        self.tasks.push(None);
        id
    }
}

/// A project's detail: its kind and Java toolchain: `application · java 17`.
fn project_detail(p: &GradleProject) -> String {
    let has = |id: &str| p.plugins.iter().any(|x| x == id);
    let kind = if has("application") {
        "application"
    } else if has("org.jetbrains.kotlin.jvm") {
        "kotlin"
    } else if has("java-library") {
        "library"
    } else if has("java") {
        "java"
    } else {
        ""
    };
    match (kind, p.toolchain) {
        ("", None) => String::new(),
        (k, None) => k.to_string(),
        ("", Some(v)) => format!("java {v}"),
        (k, Some(v)) => format!("{k} \u{b7} java {v}"),
    }
}

/// A project's label: its path (`:app`), the root's its name.
fn project_label(p: &GradleProject) -> String {
    if p.path == ":" {
        p.name.clone()
    } else {
        p.path.clone()
    }
}

/// A task's path in its project: `:app:test`, the root's `:test`.
pub(crate) fn task_path(p: &GradleProject, task: &str) -> String {
    if p.path == ":" {
        format!(":{task}")
    } else {
        format!("{}:{task}", p.path)
    }
}

pub(crate) fn rows(projects: &[GradleProject], query: &str, root_name: &str) -> Rows {
    let mut r = Rows {
        nodes: vec![node(root_name, 0, 0, true)],
        icons: vec![None],
        details: vec![None],
        spans: vec![None],
        srcs: vec![None],
        tasks: vec![None],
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
        // Tasks by group, ungrouped ones last as "other" (IntelliJ's).
        let mut groups: Vec<(String, Vec<&crate::tooling::gradle::Task>)> = Vec::new();
        for t in p.tasks.iter().filter(|t| shows(&t.name)) {
            let g = t.group.clone().unwrap_or_else(|| "other".into());
            match groups.iter_mut().find(|(n, _)| *n == g) {
                Some((_, ts)) => ts.push(t),
                None => groups.push((g, vec![t])),
            }
        }
        groups.sort_by(|a, b| (a.0 == "other").cmp(&(b.0 == "other")).then(a.0.cmp(&b.0)));
        let deps: Vec<_> = p
            .dependencies
            .iter()
            .filter(|d| shows(&d.label()))
            .collect();
        if !query.is_empty() && project_hit.is_none() && groups.is_empty() && deps.is_empty() {
            continue;
        }
        let id = r.push(
            0,
            node(&label, 0, 1, true),
            icon(include_bytes!("../../../icons/gradle.svg")),
            project_detail(p),
            project_hit,
            p.build_file.clone(),
        );
        if !groups.is_empty() {
            let tid = r.push(
                id,
                node("Tasks", id, 2, true),
                folder(),
                String::new(),
                None,
                None,
            );
            for (g, ts) in groups {
                let gid = r.push(
                    tid,
                    node(&g, tid, 3, true),
                    folder(),
                    ts.len().to_string(),
                    None,
                    None,
                );
                for t in ts {
                    let n = r.push(
                        gid,
                        node(&t.name, gid, 4, false),
                        oxide_ui::icons::run_run().clone(),
                        String::new(),
                        hit(&t.name),
                        None,
                    );
                    r.tasks[n as usize] = Some(task_path(p, &t.name));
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
                let target = d.project.as_ref().and_then(|path| {
                    projects
                        .iter()
                        .find(|q| &q.path == path)
                        .and_then(|q| q.build_file.clone())
                });
                let spans = hit(&label);
                r.push(
                    did,
                    node(&label, did, 3, false),
                    oxide_ui::icons::module().clone(),
                    d.configuration.clone(),
                    spans,
                    target,
                );
            }
        }
        if !p.source_sets.is_empty() && query.is_empty() {
            let sid = r.push(
                id,
                node("Source Sets", id, 2, true),
                folder(),
                String::new(),
                None,
                None,
            );
            for s in &p.source_sets {
                let n = r.push(
                    sid,
                    node(&s.name, sid, 3, true),
                    folder(),
                    String::new(),
                    None,
                    None,
                );
                for d in &s.dirs {
                    let rel = d
                        .strip_prefix(&p.dir)
                        .unwrap_or(d)
                        .to_string_lossy()
                        .into_owned();
                    let missing = if d.is_dir() { "" } else { "missing" };
                    r.push(
                        n,
                        node(&rel, n, 4, false),
                        folder(),
                        missing.to_string(),
                        None,
                        None,
                    );
                }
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
        None => Err("Syncing…".to_string()),
        Some(Err(e)) => Err(format!("Gradle sync failed: {e}")),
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
            (true, true) => Some("No projects in this build"),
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
    *view.tasks.borrow_mut() = r.tasks;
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
