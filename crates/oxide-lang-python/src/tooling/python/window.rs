//! The Python Packages tool window (D-524), in the Go Modules window's way
//! (D-418): a filter over a tree of the project's environment (its Python
//! and what made it), its declared dependencies (with the version
//! installed, or not installed) and everything installed. Typing in the
//! filter keeps what contains it, matches highlighted. Enter or a
//! double-click on a dependency opens the file that declares it.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_render::{Icon, SpanStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, SearchField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, NodeSpans, TreeView};

use crate::tooling::python::env::{Dependency, Environment, Manager, normalize};

/// What a read of the project found.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct State {
    pub env: Option<Environment>,
    pub deps: Vec<Dependency>,
    pub manager: Manager,
}

/// What the window shows and what it's been asked, shared by its widgets
/// and the task (`PythonEnv::poll` rebuilds the tree when it's `dirty`).
#[derive(Default)]
pub(crate) struct View {
    pub tree: Cell<Option<WidgetId>>,
    /// A line over the tree: reading, no environment, no matches.
    pub note: Cell<Option<WidgetId>>,
    pub query: RefCell<String>,
    pub state: RefCell<Option<State>>,
    pub dirty: Cell<bool>,
    /// Each node's file: a dependency's declaring file.
    pub srcs: RefCell<Vec<Option<PathBuf>>>,
    /// Files asked for, for the workbench to open.
    pub opens: RefCell<Vec<PathBuf>>,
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
        SearchField::new("Filter packages").on_change(move |_, text| {
            *v.query.borrow_mut() = text.trim().to_string();
            v.dirty.set(true);
        }),
    );
    let margin = oxide_ui::kit::taffy::LengthPercentageAuto::length;
    let note = tree.add_child(
        host,
        Label::new("Reading the environment…")
            .color(theme::TEXT_MUTED)
            .with_style(Style {
                flex_shrink: 0.0,
                margin: oxide_ui::kit::taffy::Rect {
                    left: margin(12.0),
                    right: margin(8.0),
                    top: margin(2.0),
                    bottom: margin(4.0),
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
    let at = n.find(&q)?;
    Some(if n.len() == name.len() {
        at..at + q.len()
    } else {
        0..0
    })
}

/// The tree: its nodes, icons, right-hand details, highlighted matches,
/// and each node's file.
pub(crate) struct Rows {
    pub nodes: Vec<Node>,
    pub icons: Vec<Option<Icon>>,
    pub details: Vec<Option<Vec<String>>>,
    pub spans: Vec<Option<NodeSpans>>,
    pub srcs: Vec<Option<PathBuf>>,
}

impl Rows {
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

/// The environment's row: its Python and folder (`Python 3.13.1 (.venv)`),
/// with what made it as the detail (`uv 0.5.1`, `venv`). Details stay
/// short: the tree's detail column is as wide as the widest.
pub(crate) fn env_row(e: &Environment) -> (String, String) {
    let dir = e.dir.file_name().map_or_else(
        || e.dir.display().to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    let name = match &e.version {
        Some(v) => format!("Python {v} ({dir})"),
        None => dir,
    };
    (name, e.made_by.clone())
}

pub(crate) fn rows(s: &State, query: &str) -> Rows {
    let mut r = Rows {
        nodes: vec![node("", 0, 0, true)],
        icons: vec![None],
        details: vec![None],
        spans: vec![None],
        srcs: vec![None],
    };
    let hit = |name: &str| {
        found(name, query).map(|range| {
            vec![(
                range,
                SpanStyle {
                    color: theme::MATCH_TEXT.get(),
                    bold: true,
                    ..Default::default()
                },
            )]
        })
    };
    let shows = |name: &str| query.is_empty() || found(name, query).is_some();
    if let Some(e) = &s.env {
        let (name, detail) = env_row(e);
        r.push(
            0,
            node(&name, 0, 1, false),
            oxide_ui::icons::folder().clone(),
            detail,
            None,
            None,
        );
    }
    let installed = |name: &str| {
        let n = normalize(name);
        s.env
            .as_ref()?
            .installed
            .iter()
            .find(|i| normalize(&i.name) == n)
            .map(|i| i.version.clone())
    };
    let deps: Vec<&Dependency> = s.deps.iter().filter(|d| shows(&d.name)).collect();
    if !deps.is_empty() {
        let id = r.push(
            0,
            node("Dependencies", 0, 1, true),
            oxide_ui::icons::folder().clone(),
            deps.len().to_string(),
            None,
            None,
        );
        // By group (`project`, `dev`, an extra, a requirements file), in
        // the order they're declared.
        let mut groups: Vec<&str> = Vec::new();
        for d in &deps {
            if !groups.contains(&d.group.as_str()) {
                groups.push(&d.group);
            }
        }
        for g in groups {
            let in_group: Vec<&&Dependency> = deps.iter().filter(|d| d.group == g).collect();
            let gid = r.push(
                id,
                node(g, id, 2, true),
                oxide_ui::icons::folder().clone(),
                in_group.len().to_string(),
                None,
                None,
            );
            for d in in_group {
                let version = installed(&d.name).unwrap_or_else(|| "not installed".into());
                r.push(
                    gid,
                    node(&d.name, gid, 3, false),
                    oxide_ui::icons::module().clone(),
                    version,
                    hit(&d.name),
                    Some(d.file.clone()),
                );
            }
        }
    }
    if let Some(e) = &s.env {
        let all: Vec<_> = e.installed.iter().filter(|i| shows(&i.name)).collect();
        if !all.is_empty() {
            let id = r.push(
                0,
                node("Installed", 0, 1, true),
                oxide_ui::icons::folder().clone(),
                all.len().to_string(),
                None,
                None,
            );
            for i in all {
                r.push(
                    id,
                    node(&i.name, id, 2, false),
                    oxide_ui::icons::module().clone(),
                    i.version.clone(),
                    hit(&i.name),
                    None,
                );
            }
        }
    }
    r
}

/// Bring the widgets up to date with the view, if it changed.
pub(crate) fn sync(tree: &mut WidgetTree, view: &View) {
    if !view.dirty.replace(false) {
        return;
    }
    let (Some(list), Some(note)) = (view.tree.get(), view.note.get()) else {
        return;
    };
    let query = view.query.borrow().clone();
    let state = view.state.borrow();
    let Some(s) = state.as_ref() else {
        set_note(tree, note, Some("Reading the environment…"));
        tree.set_hidden(list, true);
        return;
    };
    let r = rows(s, &query);
    let empty = r.nodes.len() == 1;
    let missing = format!(
        "No virtual environment: Create Virtual Environment makes `.venv` with {}",
        if s.manager == Manager::Uv {
            "uv"
        } else {
            "venv"
        }
    );
    set_note(
        tree,
        note,
        match (empty, query.is_empty(), s.env.is_none()) {
            (true, false, _) => Some("Nothing matches"),
            (_, true, true) => Some(&missing),
            (true, true, false) => Some("No packages"),
            _ => None,
        },
    );
    tree.set_hidden(list, empty);
    let Some(v) = tree.get_mut::<TreeView>(list) else {
        return;
    };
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
mod tests {
    use super::*;
    use crate::tooling::python::env::Installed;

    #[test]
    fn rows_mark_what_is_installed() {
        let s = State {
            env: Some(Environment {
                dir: PathBuf::from("/p/.venv"),
                python: PathBuf::from("/p/.venv/bin/python"),
                version: Some("3.13.1".into()),
                made_by: "uv 0.5.1".into(),
                installed: vec![Installed {
                    name: "pytest".into(),
                    version: "8.3.4".into(),
                }],
            }),
            deps: vec![
                Dependency {
                    name: "PyTest".into(),
                    spec: "PyTest>=8".into(),
                    group: "dev".into(),
                    file: PathBuf::from("/p/pyproject.toml"),
                },
                Dependency {
                    name: "requests".into(),
                    spec: "requests".into(),
                    group: "project".into(),
                    file: PathBuf::from("/p/pyproject.toml"),
                },
            ],
            manager: Manager::Uv,
        };
        let r = rows(&s, "");
        let names: Vec<&str> = r.nodes.iter().map(|n| &*n.name).collect();
        assert_eq!(
            names,
            [
                "",
                "Python 3.13.1 (.venv)",
                "Dependencies",
                "dev",
                "PyTest",
                "project",
                "requests",
                "Installed",
                "pytest"
            ]
        );
        let detail = |i: usize| {
            r.details[i]
                .as_ref()
                .map(|d| d[0].clone())
                .unwrap_or_default()
        };
        assert_eq!(detail(1), "uv 0.5.1");
        assert_eq!(detail(4), "8.3.4", "installed, matched by its normal name");
        assert_eq!(detail(6), "not installed");
        assert_eq!(
            r.srcs[4].as_deref(),
            Some(std::path::Path::new("/p/pyproject.toml"))
        );
        let r = rows(&s, "req");
        let names: Vec<&str> = r.nodes.iter().map(|n| &*n.name).collect();
        assert_eq!(
            names,
            [
                "",
                "Python 3.13.1 (.venv)",
                "Dependencies",
                "project",
                "requests"
            ]
        );
    }
}
