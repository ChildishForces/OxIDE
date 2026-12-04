//! The Endpoints tool window (D-914), IntelliJ's: the project's web
//! endpoints, found by the languages (a web framework's routes), grouped by framework,
//! each its method and path with its handler and place; filtered by
//! typing; Enter or a double-click goes to the handler; its menu has Go to
//! Handler, Copy URL and what languages offer (Generate Request, usages in
//! request files).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_ui::kit::taffy::{
    Dimension, FlexDirection, LengthPercentage, LengthPercentageAuto, Style,
};
use oxide_ui::kit::widgets::{Label, Panel, TextField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, TreeView};

use crate::language::Endpoint;
use crate::{Anchor, ToolWindow};

pub const ID: &str = "endpoints";

#[derive(Default)]
struct Ui {
    tree: Cell<Option<WidgetId>>,
    field: Cell<Option<WidgetId>>,
    empty: Cell<Option<WidgetId>>,
    opened: RefCell<Vec<u32>>,
    menu_at: Cell<Option<(u32, (f32, f32))>>,
}

/// What the window asks the workbench for.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Go to an endpoint's handler.
    Open(PathBuf, u32),
    /// An endpoint's menu, at a window point.
    Menu(Endpoint, (f32, f32)),
}

#[derive(Default)]
pub struct EndpointsWindow {
    ui: Rc<Ui>,
    list: Vec<Endpoint>,
    filter: String,
    /// Each tree node's endpoint (`None` for groups).
    rows: Vec<Option<usize>>,
    root: PathBuf,
    dirty: bool,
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

impl EndpointsWindow {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            ..Default::default()
        }
    }

    pub fn tool_window(&self) -> ToolWindow {
        let ui = self.ui.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: ID.into(),
            title: "Endpoints".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_endpoints().clone()),
            stripe_label: "Ep".into(),
            keys: None,
            open: false,
            title_widget: None,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, _| content(tree, &ui)),
        }
    }

    /// Whether there's anything to list (its stripe button shows).
    pub fn any(&self) -> bool {
        !self.list.is_empty()
    }

    pub fn endpoints(&self) -> &[Endpoint] {
        &self.list
    }

    /// The endpoints found now.
    pub fn set(&mut self, list: Vec<Endpoint>) {
        if list != self.list {
            self.list = list;
            self.dirty = true;
        }
    }

    /// Each frame while it's built: the filter, the tree, its requests.
    pub fn sync(&mut self, tree: &mut WidgetTree) -> Vec<Request> {
        let Some(list) = self.ui.tree.get() else {
            return Vec::new();
        };
        if let Some(f) = self.ui.field.get() {
            let text = tree
                .get_mut_quiet::<TextField>(f)
                .map(|t| t.text().to_string())
                .unwrap_or_default();
            if text != self.filter {
                self.filter = text;
                self.dirty = true;
            }
        }
        if self.dirty {
            self.dirty = false;
            self.rebuild(tree, list);
        }
        let mut out = Vec::new();
        for n in self.ui.opened.borrow_mut().drain(..) {
            if let Some(Some(i)) = self.rows.get(n as usize)
                && let Some(e) = self.list.get(*i)
            {
                out.push(Request::Open(e.file.clone(), e.line));
            }
        }
        if let Some((n, at)) = self.ui.menu_at.take()
            && let Some(Some(i)) = self.rows.get(n as usize)
            && let Some(e) = self.list.get(*i)
        {
            out.push(Request::Menu(e.clone(), at));
        }
        out
    }

    fn rebuild(&mut self, tree: &mut WidgetTree, list: WidgetId) {
        let q = self.filter.trim().to_lowercase();
        let mut nodes = vec![node("", 0, 0, true)];
        let mut details: Vec<Option<String>> = vec![None];
        let mut rows: Vec<Option<usize>> = vec![None];
        let mut groups: Vec<(String, u32)> = Vec::new();
        for (i, e) in self.list.iter().enumerate() {
            let title = format!("{} {}", e.method, e.path);
            let where_ = format!(
                "{}{}:{}",
                e.handler
                    .as_deref()
                    .map(|h| format!("{h} · "))
                    .unwrap_or_default(),
                e.file.strip_prefix(&self.root).unwrap_or(&e.file).display(),
                e.line + 1
            );
            if !q.is_empty()
                && !title.to_lowercase().contains(&q)
                && !where_.to_lowercase().contains(&q)
            {
                continue;
            }
            let g = match groups.iter().find(|(f, _)| *f == e.framework) {
                Some((_, g)) => *g,
                None => {
                    let g = nodes.len() as u32;
                    nodes.push(node(&e.framework, 0, 1, true));
                    nodes[0].children.push(g);
                    details.push(None);
                    rows.push(None);
                    groups.push((e.framework.clone(), g));
                    g
                }
            };
            let id = nodes.len() as u32;
            nodes.push(node(&title, g, 2, false));
            nodes[g as usize].children.push(id);
            details.push(Some(where_));
            rows.push(Some(i));
        }
        let empty = rows.iter().all(Option::is_none);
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
            v.set_node_details(details.into_iter().map(|d| d.map(|d| vec![d])).collect());
            v.set_node_icons(
                rows.iter()
                    .map(|r| r.map(|_| oxide_ui::icons::endpoint().clone()))
                    .collect(),
            );
            v.expand_all();
        }
        self.rows = rows;
    }

    /// Select the endpoint `method path` (the gutter's link).
    pub fn reveal(&mut self, tree: &mut WidgetTree, method: &str, path: &str) {
        if let Some(f) = self.ui.field.get()
            && let Some(t) = tree.get_mut::<TextField>(f)
            && !t.text().is_empty()
        {
            t.set_text("");
            self.filter.clear();
            self.dirty = true;
        }
        let Some(list) = self.ui.tree.get() else {
            return;
        };
        if self.dirty {
            self.dirty = false;
            self.rebuild(tree, list);
        }
        let Some(n) = self.rows.iter().position(|r| {
            r.and_then(|i| self.list.get(i))
                .is_some_and(|e| e.method == method && e.path == path)
        }) else {
            return;
        };
        if let Some(v) = tree.get_mut::<TreeView>(list) {
            v.select_node(n as u32);
        }
        tree.set_focus(Some(list));
    }
}

fn content(tree: &mut WidgetTree, ui: &Rc<Ui>) -> WidgetId {
    let col = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Column,
        flex_grow: 1.0,
        size: oxide_ui::kit::taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::percent(1.0),
        },
        min_size: oxide_ui::kit::taffy::Size {
            width: LengthPercentageAuto::length(0.0),
            height: LengthPercentageAuto::length(0.0),
        },
        ..Default::default()
    }));
    // A hairline under the header, as the other bottom windows'.
    crate::build::hairline(tree, col, false);
    let bar = tree.add_child(
        col,
        Panel::new(Style {
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: LengthPercentage::length(8.0),
                right: LengthPercentage::length(8.0),
                top: LengthPercentage::length(4.0),
                bottom: LengthPercentage::length(4.0),
            },
            ..Default::default()
        }),
    );
    let field = tree.add_child(
        bar,
        TextField::new("Filter by method, path or handler").width(320.0),
    );
    ui.field.set(Some(field));
    let empty = tree.add_child(
        col,
        Label::new("No endpoints: the web frameworks' routes in the project show here")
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
    let (o, m) = (ui.clone(), ui.clone());
    let mut view = TreeView::new(FileTree {
        root: PathBuf::new(),
        nodes: vec![node("", 0, 0, true)],
        mounts: Vec::new(),
    })
    .on_open_node(move |_, n| o.opened.borrow_mut().push(n))
    .on_menu_node(move |_, n, at| m.menu_at.set(Some((n, at))));
    view.set_hide_root(true);
    view.set_inset_top(3.0);
    let list = tree.add_child(col, view);
    tree.set_hidden(list, true);
    ui.tree.set(Some(list));
    col
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ep(method: &str, path: &str) -> Endpoint {
        Endpoint {
            framework: "web".into(),
            method: method.into(),
            path: path.into(),
            handler: Some("h".into()),
            file: PathBuf::from("/p/src/a.rs"),
            line: 4,
            query: Vec::new(),
            base_url: None,
            route: None,
        }
    }

    #[test]
    fn lists_filters_and_opens_endpoints() {
        let mut tree = WidgetTree::new();
        let mut w = EndpointsWindow::new(PathBuf::from("/p"));
        let root = (w.tool_window().content)(&mut tree, &crate::WorkbenchHandle::default());
        tree.set_root(root);
        w.set(vec![
            ep("GET", "/todos"),
            ep("POST", "/todos"),
            ep("GET", "/health"),
        ]);
        w.sync(&mut tree);
        let list = w.ui.tree.get().unwrap();
        assert_eq!(
            tree.get_mut::<TreeView>(list).unwrap().row_count(),
            4,
            "a group, three rows"
        );
        tree.get_mut::<TextField>(w.ui.field.get().unwrap())
            .unwrap()
            .set_text("post");
        w.sync(&mut tree);
        assert_eq!(tree.get_mut::<TreeView>(list).unwrap().row_count(), 2);
        w.ui.opened.borrow_mut().push(2);
        assert_eq!(
            w.sync(&mut tree),
            [Request::Open(PathBuf::from("/p/src/a.rs"), 4)]
        );
        assert!(crate::language::endpoint_matches(
            "/todos/{id}",
            "/todos/42?x=1"
        ));
        assert!(crate::language::endpoint_matches(
            "/files/*rest",
            "/files/a/b"
        ));
        assert!(!crate::language::endpoint_matches("/todos/{id}", "/todos"));
        assert!(!crate::language::endpoint_matches("/todos", "/users"));
    }
}
