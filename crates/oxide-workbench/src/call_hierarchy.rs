//! Call Hierarchy (⌃⌥H, D-596), IntelliJ's: the function at the caret and
//! its callers (or callees), a level at a time, from the language server's
//! `callHierarchy` requests, in the Hierarchy tool window (right). Each
//! level is asked for when it's expanded; a function that calls itself
//! further up isn't expanded again. A toolbar down the left switches
//! between callers and callees, asks again, and collapses everything.
//! Enter or a double-click goes to a caller's call (to the callee itself,
//! for callees). The window is unavailable until it has something to show.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use oxide_lsp::{RequestId, uri_to_path};
use oxide_render::SpanStyle;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Size, Style};
use oxide_ui::kit::widgets::{IconBar, Panel};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, NodeSpans, TreeView};
use serde_json::{Value, json};

use crate::analysis::Analysis;
use crate::{Anchor, ToolWindow};

/// Where each node goes: its file and (line, UTF-16 column).
type Targets = Rc<RefCell<Vec<(PathBuf, (u32, u32))>>>;

/// The tool window's id (`toolwindow.hierarchy`).
pub const ID: &str = "hierarchy";

/// The toolbar's buttons.
pub const CALLERS: usize = 0;
pub const CALLEES: usize = 1;
pub const REFRESH: usize = 2;
pub const COLLAPSE: usize = 3;

/// Which way the tree goes from the function.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Direction {
    /// Who calls it (IntelliJ's Caller Methods Hierarchy).
    #[default]
    Callers,
    /// What it calls.
    Callees,
}

impl Direction {
    fn method(self) -> &'static str {
        match self {
            Direction::Callers => "callHierarchy/incomingCalls",
            Direction::Callees => "callHierarchy/outgoingCalls",
        }
    }
}

/// A function in the tree, from the server's `CallHierarchyItem`.
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// The item, as the server gave it (asked about again as it is).
    pub item: Value,
    pub name: String,
    pub path: PathBuf,
    /// Where going to it goes (line, UTF-16 column): a caller's first call,
    /// else the function's name.
    pub at: (u32, u32),
    /// How many calls (1 for the function itself).
    pub calls: usize,
}

/// `item` (a `CallHierarchyItem`) as a call, if it's one.
pub fn call_item(item: &Value) -> Option<Call> {
    let name = item["name"].as_str()?.to_string();
    let path = uri_to_path(item["uri"].as_str()?)?;
    let start = &item["selectionRange"]["start"];
    let at = (
        start["line"].as_u64()? as u32,
        start["character"].as_u64()? as u32,
    );
    Some(Call {
        item: item.clone(),
        name,
        path,
        at,
        calls: 1,
    })
}

/// A level's answer (`CallHierarchyIncomingCall`s or `…OutgoingCall`s).
pub fn calls(answer: &Value, direction: Direction) -> Vec<Call> {
    let key = match direction {
        Direction::Callers => "from",
        Direction::Callees => "to",
    };
    let Some(list) = answer.as_array() else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|c| {
            let mut call = call_item(&c[key])?;
            let ranges = c["fromRanges"].as_array().map_or(&[][..], Vec::as_slice);
            call.calls = ranges.len().max(1);
            // A caller's calls are in its own file: go to the first.
            if direction == Direction::Callers
                && let Some(r) = ranges.first()
                && let (Some(l), Some(ch)) = (
                    r["start"]["line"].as_u64(),
                    r["start"]["character"].as_u64(),
                )
            {
                call.at = (l as u32, ch as u32);
            }
            Some(call)
        })
        .collect()
}

/// The same function (to stop at recursion).
fn same(a: &Value, b: &Value) -> bool {
    a["uri"] == b["uri"] && a["selectionRange"] == b["selectionRange"]
}

struct Entry {
    call: Call,
    parent: u32,
    depth: u16,
    /// `None` until asked for and answered.
    children: Option<Vec<u32>>,
    /// It's an ancestor again: not expanded.
    recursive: bool,
}

#[derive(Default)]
pub struct CallHierarchy {
    view: Rc<Cell<Option<WidgetId>>>,
    bar: Rc<Cell<Option<WidgetId>>>,
    clicks: Rc<RefCell<Vec<usize>>>,
    /// Where each node goes, for the tree's open callback.
    targets: Targets,
    server: usize,
    direction: Direction,
    entries: Vec<Entry>,
    /// Levels asked for: (server, id, node).
    pending: Vec<(usize, RequestId, u32)>,
    /// Whether the tree changed since it was last given to the view.
    dirty: bool,
    /// The theme it was given in (its labels' colours are resolved).
    theme: u64,
}

impl CallHierarchy {
    pub fn action() -> Action {
        Action(format!("toolwindow.{ID}").into())
    }

    /// Whether it has a function to show (else the window is unavailable).
    pub fn has_root(&self) -> bool {
        !self.entries.is_empty()
    }

    /// The Hierarchy tool window (right).
    pub fn tool_window(&self) -> ToolWindow {
        let (view_cell, bar_cell) = (self.view.clone(), self.bar.clone());
        let (clicks, targets) = (self.clicks.clone(), self.targets.clone());
        ToolWindow {
            controls: crate::Controls::default(),
            id: ID.into(),
            title: "Hierarchy".into(),
            anchor: Anchor::Right,
            icon: Some(oxide_ui::icons::tool_window_hierarchy().clone()),
            stripe_label: "H".into(),
            keys: None,
            open: false,
            title_widget: None,
            title_accessory: None,
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                let row = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Row,
                    flex_grow: 1.0,
                    size: Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::percent(1.0),
                    },
                    min_size: Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                }));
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
                    }),
                );
                let c = clicks.clone();
                let mut bar = IconBar::new(vec![
                    (
                        oxide_ui::icons::hierarchy_supertypes().clone(),
                        "Caller Hierarchy".into(),
                    ),
                    (
                        oxide_ui::icons::hierarchy_subtypes().clone(),
                        "Callee Hierarchy".into(),
                    ),
                    (oxide_ui::icons::refresh().clone(), "Refresh".into()),
                    (
                        oxide_ui::icons::general_collapse_all().clone(),
                        "Collapse All".into(),
                    ),
                ])
                .vertical()
                .groups(&[2, 1, 1])
                .on_click(move |_, i| c.borrow_mut().push(i));
                bar.set_on(CALLERS, true);
                bar_cell.set(Some(tree.add_child(side, bar)));
                let (t, handle) = (targets.clone(), wb.clone());
                let mut view = TreeView::new(empty_tree())
                    .owner_loads()
                    .expanding()
                    .on_open_node(move |_, n| {
                        if let Some((path, at)) = t.borrow().get(n as usize) {
                            handle.open_at(path.clone(), *at);
                        }
                    });
                view.set_root_detail(String::new());
                let host = tree.add_child(
                    row,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        min_size: Size {
                            width: LengthPercentageAuto::length(0.0),
                            height: LengthPercentageAuto::length(0.0),
                        },
                        ..Default::default()
                    }),
                );
                view_cell.set(Some(tree.add_child(host, view)));
                row
            }),
        }
    }

    /// Show `item`'s hierarchy, asked of `server`, and ask for its first
    /// level.
    pub fn show(&mut self, analysis: &mut Analysis, server: usize, item: Value) {
        let Some(call) = call_item(&item) else {
            return;
        };
        self.forget(analysis);
        self.server = server;
        self.entries = vec![Entry {
            call,
            parent: 0,
            depth: 0,
            children: None,
            recursive: false,
        }];
        self.dirty = true;
        self.ask(analysis, 0);
    }

    #[cfg(test)]
    pub fn direction(&self) -> Direction {
        self.direction
    }

    /// Stop waiting for levels asked for.
    fn forget(&mut self, analysis: &mut Analysis) {
        let ids: Vec<_> = self.pending.drain(..).map(|(s, id, _)| (s, id)).collect();
        analysis.forget(&ids);
    }

    fn ask(&mut self, analysis: &mut Analysis, node: u32) {
        if self.pending.iter().any(|p| p.2 == node) {
            return;
        }
        let Some(e) = self.entries.get(node as usize) else {
            return;
        };
        let params = json!({ "item": e.call.item });
        match analysis.ask(self.server, self.direction.method(), params) {
            Some(id) => self.pending.push((self.server, id, node)),
            // No server: nothing below.
            None => self.answered(node, Vec::new()),
        }
    }

    /// `node`'s level came: its children, those already above it not to
    /// be expanded again.
    fn answered(&mut self, node: u32, calls: Vec<Call>) {
        let depth = self.entries[node as usize].depth + 1;
        let mut kids = Vec::with_capacity(calls.len());
        for call in calls {
            let mut up = Some(node);
            let mut recursive = false;
            while let Some(a) = up {
                let e = &self.entries[a as usize];
                if same(&e.call.item, &call.item) {
                    recursive = true;
                    break;
                }
                up = (a != 0).then_some(e.parent);
            }
            kids.push(self.entries.len() as u32);
            self.entries.push(Entry {
                call,
                parent: node,
                depth,
                children: None,
                recursive,
            });
        }
        self.entries[node as usize].children = Some(kids);
        self.dirty = true;
    }

    /// Each frame: the answers that came, the levels expanded and the
    /// toolbar's clicks; the tree given to the view if it changed.
    pub fn sync(&mut self, tree: &mut WidgetTree, analysis: &mut Analysis) {
        // Its own answers; others' stay for them (auto-import's, D-601).
        let mine: Vec<_> = analysis
            .answers
            .extract_if(.., |(s, id, _)| {
                self.pending.iter().any(|p| (p.0, p.1) == (*s, *id))
            })
            .collect();
        for (s, id, answer) in mine {
            if let Some(i) = self.pending.iter().position(|p| (p.0, p.1) == (s, id)) {
                let (_, _, node) = self.pending.remove(i);
                let calls = answer.map_or_else(Vec::new, |a| calls(&a, self.direction));
                self.answered(node, calls);
            }
        }
        let clicks = std::mem::take(&mut *self.clicks.borrow_mut());
        for c in clicks {
            match c {
                CALLERS | CALLEES => {
                    let d = if c == CALLERS {
                        Direction::Callers
                    } else {
                        Direction::Callees
                    };
                    if d != self.direction {
                        self.direction = d;
                        self.set_toolbar(tree);
                        self.refresh(analysis);
                    }
                }
                REFRESH => self.refresh(analysis),
                COLLAPSE => {
                    if let Some(view) = self.view.get()
                        && let Some(v) = tree.get_mut::<TreeView>(view)
                    {
                        v.collapse_all();
                        tree.invalidate(tree.frame(view));
                    }
                }
                _ => {}
            }
        }
        let Some(view) = self.view.get() else {
            return;
        };
        let loads = tree
            .get_mut_quiet::<TreeView>(view)
            .map(TreeView::take_loads)
            .unwrap_or_default();
        for n in loads {
            self.ask(analysis, n);
        }
        if self.dirty || (self.theme != theme::generation() && self.has_root()) {
            self.dirty = false;
            self.theme = theme::generation();
            self.give(tree, view);
        }
    }

    /// The same function again, from the top (the direction changed, or
    /// Refresh).
    fn refresh(&mut self, analysis: &mut Analysis) {
        if let Some(root) = self.entries.first().map(|e| e.call.item.clone()) {
            let server = self.server;
            self.show(analysis, server, root);
        }
    }

    fn set_toolbar(&self, tree: &mut WidgetTree) {
        if let Some(bar) = self.bar.get()
            && let Some(b) = tree.get_mut_quiet::<IconBar>(bar)
        {
            let r = [
                b.set_on(CALLERS, self.direction == Direction::Callers),
                b.set_on(CALLEES, self.direction == Direction::Callees),
            ];
            for r in r.into_iter().flatten() {
                tree.invalidate(r);
            }
        }
    }

    /// The tree as the view shows it.
    pub fn file_tree(&self) -> FileTree {
        let mut nodes: Vec<Node> = self
            .entries
            .iter()
            .zip(self.labels())
            .map(|(e, (label, _))| {
                let open = !e.recursive && e.children.as_ref().is_none_or(|c| !c.is_empty());
                Node {
                    name: label.into(),
                    parent: e.parent,
                    children: e.children.clone().unwrap_or_default(),
                    is_dir: open,
                    depth: e.depth,
                    kind: None,
                    unloaded: open && e.children.is_none(),
                    member: None,
                    nested: false,
                }
            })
            .collect();
        if nodes.is_empty() {
            return empty_tree();
        }
        // The function itself always shows its level.
        nodes[0].is_dir = true;
        FileTree {
            root: PathBuf::new(),
            nodes,
            mounts: Vec::new(),
        }
    }

    /// Each node's label: its name, then (muted) its file and line, and
    /// how many calls if more than one, as IntelliJ shows them.
    fn labels(&self) -> Vec<(String, NodeSpans)> {
        let plain = SpanStyle {
            color: theme::UI_TEXT.get(),
            ..SpanStyle::default()
        };
        let muted = SpanStyle {
            color: theme::UI_TEXT_SECONDARY.get(),
            ..SpanStyle::default()
        };
        self.entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let c = &e.call;
                let file = c.path.file_name().map_or_else(
                    || c.path.display().to_string(),
                    |f| f.to_string_lossy().into_owned(),
                );
                let mut text = format!("{}  {file}:{}", c.name, c.at.0 + 1);
                if c.calls > 1 {
                    text.push_str(&format!("  ({} calls)", c.calls));
                }
                let n = c.name.len();
                let spans = vec![
                    (
                        0..n,
                        SpanStyle {
                            bold: i == 0,
                            ..plain
                        },
                    ),
                    (n..text.len(), muted),
                ];
                (text, spans)
            })
            .collect()
    }

    fn give(&self, tree: &mut WidgetTree, view: WidgetId) {
        *self.targets.borrow_mut() = self
            .entries
            .iter()
            .map(|e| (e.call.path.clone(), e.call.at))
            .collect();
        let fresh = self.entries.len() == 1 && self.entries[0].children.is_none();
        if let Some(v) = tree.get_mut::<TreeView>(view) {
            v.set_tree(self.file_tree());
            v.set_iconless(vec![true; self.entries.len().max(1)]);
            v.set_node_spans(self.labels().into_iter().map(|(_, s)| Some(s)).collect());
            if fresh {
                v.collapse_all();
            }
            // The function's level shows as it comes.
            if v.row_count() > 0 && !v.is_expanded(0) {
                v.set_expanded(0, true);
            }
        }
        tree.invalidate(tree.frame(view));
    }

    #[cfg(test)]
    /// The rows as shown (tests): each row's name and detail.
    pub fn rows(&self, tree: &mut WidgetTree) -> Vec<String> {
        let Some(v) = self
            .view
            .get()
            .and_then(|v| tree.get_mut_quiet::<TreeView>(v))
        else {
            return Vec::new();
        };
        (0..v.row_count())
            .map(|r| {
                let n = v.node_at(r);
                let e = &self.entries[n as usize];
                format!("{}{}", "  ".repeat(e.depth as usize), e.call.name)
            })
            .collect()
    }

    #[cfg(test)]
    /// Expand row `row` as a click would (tests).
    pub fn expand_row(&self, tree: &mut WidgetTree, row: usize) {
        if let Some(v) = self.view.get().and_then(|v| tree.get_mut::<TreeView>(v)) {
            v.set_expanded(row, true);
        }
    }

    #[cfg(test)]
    /// Show `root` without asking for anything (tests).
    pub fn set_for_tests(&mut self, root: Call) {
        self.entries = vec![Entry {
            call: root,
            parent: 0,
            depth: 0,
            children: None,
            recursive: false,
        }];
        self.dirty = true;
    }

    #[cfg(test)]
    /// `node`'s level, as if answered (tests).
    pub fn answer_for_tests(&mut self, node: u32, calls: Vec<Call>) {
        self.answered(node, calls);
    }

    #[cfg(test)]
    /// Click toolbar button `i` (tests).
    pub fn click_for_tests(&self, i: usize) {
        self.clicks.borrow_mut().push(i);
    }

    #[cfg(test)]
    /// Where node `n` goes.
    pub fn target(&self, n: usize) -> Option<(&std::path::Path, (u32, u32))> {
        self.entries
            .get(n)
            .map(|e| (e.call.path.as_path(), e.call.at))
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

#[cfg(test)]
mod tests {
    use super::*;

    fn item(name: &str, file: &str, line: u32) -> Value {
        let r = json!({ "start": { "line": line, "character": 4 }, "end": { "line": line, "character": 8 } });
        json!({ "name": name, "kind": 12, "uri": format!("file:///p/{file}"), "range": r, "selectionRange": r })
    }

    /// Callers go to their first call; callees to themselves; the count
    /// of calls kept.
    #[test]
    fn answers_become_calls() {
        let from = json!([{ "from": item("main", "main.rs", 3), "fromRanges": [
            { "start": { "line": 7, "character": 10 }, "end": { "line": 7, "character": 13 } },
            { "start": { "line": 9, "character": 2 }, "end": { "line": 9, "character": 5 } },
        ] }]);
        let c = calls(&from, Direction::Callers);
        assert_eq!(c.len(), 1);
        assert_eq!(
            (c[0].name.as_str(), c[0].at, c[0].calls),
            ("main", (7, 10), 2)
        );
        assert_eq!(c[0].path, PathBuf::from("/p/main.rs"));
        let to = json!([{ "to": item("helper", "lib.rs", 20), "fromRanges": [
            { "start": { "line": 7, "character": 10 }, "end": { "line": 7, "character": 13 } },
        ] }]);
        let c = calls(&to, Direction::Callees);
        assert_eq!(
            (c[0].name.as_str(), c[0].at, c[0].calls),
            ("helper", (20, 4), 1)
        );
        assert!(calls(&Value::Null, Direction::Callers).is_empty());
        assert!(call_item(&json!({ "name": "x" })).is_none());
    }

    /// Levels as they're answered; a function calling itself further up
    /// isn't expanded again; nothing below shows as a leaf.
    #[test]
    fn levels_stop_at_recursion() {
        let mut h = CallHierarchy {
            entries: vec![Entry {
                call: call_item(&item("f", "a.rs", 1)).unwrap(),
                parent: 0,
                depth: 0,
                children: None,
                recursive: false,
            }],
            ..Default::default()
        };
        let g = call_item(&item("g", "a.rs", 5)).unwrap();
        let f = call_item(&item("f", "a.rs", 1)).unwrap();
        h.answered(0, vec![g, f]);
        let t = h.file_tree();
        assert_eq!(t.nodes[0].children, [1, 2]);
        assert!(t.nodes[1].is_dir && t.nodes[1].unloaded, "g: not asked yet");
        assert!(!t.nodes[2].is_dir, "f calls itself: not again");
        h.answered(1, Vec::new());
        let t = h.file_tree();
        assert!(!t.nodes[1].is_dir, "g: nobody calls it");
        let labels = h.labels();
        assert_eq!(labels[2].0, "f  a.rs:2");
        assert_eq!(labels[2].1[1].0, 1..9, "the place muted");
    }
}
