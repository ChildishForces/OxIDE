//! The Build tool window (D-252), IntelliJ's Build view, at the bottom: a
//! tab per kind of run (a profile's project sync is "Sync"), each showing
//! its last run as a tree of steps on the left (a status icon, the step,
//! how long it took) and its tools' output on the right, as the Run
//! window's console. Profiles report runs as [`BuildEvent`]s from their
//! background tasks; nothing here names a tool.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use oxide_render::SpanStyle;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{Label, Panel, TabBar, TabItem};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, TreeView};

use crate::console::{ConsoleDoc, ConsoleStyles, Kind};
use crate::profile::{BuildEvent, OutputKind};
use crate::{Anchor, ToolWindow};

/// How a step or run stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Running,
    Ok,
    Failed,
}

#[derive(Clone, Debug)]
struct Step {
    id: u32,
    title: String,
    state: State,
    ms: Option<f32>,
}

/// A view's last run, and the widgets showing it once built.
struct ViewRun {
    view: String,
    title: String,
    steps: Vec<Step>,
    started: Instant,
    state: State,
    /// When it ended (local `HH:MM`) and how long it took.
    ended: Option<(String, f32)>,
    message: Option<String>,
    doc: Rc<RefCell<ConsoleDoc>>,
    widgets: Option<(WidgetId, WidgetId, WidgetId)>,
}

/// The tool window's own widgets: its tab bar, where views go, and the
/// empty state.
#[derive(Default, Clone, Copy)]
struct Ids {
    bar: Option<WidgetId>,
    deck: Option<WidgetId>,
    empty: Option<WidgetId>,
}

#[derive(Default)]
pub struct Build {
    ids: Rc<Cell<Ids>>,
    /// The tab chosen in the title (its index).
    tab: Rc<Cell<Option<usize>>>,
    runs: Vec<ViewRun>,
    selected: usize,
    /// The tabs as last shown (views, selected), to set them only when
    /// they change.
    shown_tabs: (Vec<String>, usize),
}

/// `toolwindow.build`: show or hide it.
pub fn action() -> Action {
    Action(format!("toolwindow.{}", "build").into())
}

/// A duration as IntelliJ's build view shows it: `350 ms`, `2 sec, 30 ms`.
fn duration(ms: f32) -> String {
    let ms = ms.round() as u64;
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{} sec, {} ms", ms / 1000, ms % 1000)
    }
}

/// Now, local, as `HH:MM`.
fn clock() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let local = (now + oxide_ui::local_utc_offset() as i64).rem_euclid(86_400);
    format!("{:02}:{:02}", local / 3600, local % 3600 / 60)
}

impl Build {
    pub fn tool_window(&self) -> ToolWindow {
        let (ids, bar_ids, tab) = (self.ids.clone(), self.ids.clone(), self.tab.clone());
        ToolWindow {
            controls: crate::Controls::default(),
            id: "build".into(),
            title: "Build".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_build().clone()),
            stripe_label: "B".into(),
            keys: None,
            open: false,
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let t = tab.clone();
                let bar = tree.add(
                    TabBar::new()
                        .inline()
                        .small()
                        .on_select(move |_, i| t.set(Some(i))),
                );
                let mut i = bar_ids.get();
                i.bar = Some(bar);
                bar_ids.set(i);
                bar
            })),
            content: Box::new(move |tree: &mut WidgetTree, _| {
                let column = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::length(0.0),
                    },
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::auto(),
                    },
                    ..Default::default()
                }));
                hairline(tree, column, false);
                let empty = tree.add_child(
                    column,
                    Label::new("Nothing to show: a project sync or build shows here")
                        .color(theme::TEXT_MUTED),
                );
                let deck = tree.add_child(column, Panel::new(fill(FlexDirection::Column)));
                tree.set_hidden(deck, true);
                let mut i = ids.get();
                i.deck = Some(deck);
                i.empty = Some(empty);
                ids.set(i);
                column
            }),
        }
    }

    /// Take a task's events: a run starts or goes on. Returns true if one
    /// failed (the workbench shows the window then, as IntelliJ does).
    pub fn apply(&mut self, tree: &mut WidgetTree, events: Vec<BuildEvent>) -> bool {
        let mut failed = false;
        let mut current: Option<usize> = None;
        for e in events {
            match e {
                BuildEvent::Started { view, title } => {
                    let doc: Rc<RefCell<ConsoleDoc>> = Rc::default();
                    let run = ViewRun {
                        view: view.clone(),
                        title,
                        steps: Vec::new(),
                        started: Instant::now(),
                        state: State::Running,
                        ended: None,
                        message: None,
                        doc,
                        widgets: None,
                    };
                    let i = match self.runs.iter().position(|r| r.view == view) {
                        Some(i) => {
                            if let Some((row, ..)) = self.runs[i].widgets {
                                tree.remove(row);
                            }
                            self.runs[i] = run;
                            i
                        }
                        None => {
                            self.runs.push(run);
                            self.runs.len() - 1
                        }
                    };
                    self.selected = i;
                    current = Some(i);
                }
                other => {
                    // Events belong to the run that started last.
                    let Some(i) = current.or_else(|| self.latest_running()) else {
                        continue;
                    };
                    current = Some(i);
                    let run = &mut self.runs[i];
                    match other {
                        BuildEvent::Step { id, title } => run.steps.push(Step {
                            id,
                            title,
                            state: State::Running,
                            ms: None,
                        }),
                        BuildEvent::StepDone { id, ok, ms } => {
                            if let Some(s) = run.steps.iter_mut().find(|s| s.id == id) {
                                s.state = if ok { State::Ok } else { State::Failed };
                                s.ms = Some(ms);
                            }
                        }
                        BuildEvent::Output { text, kind } => {
                            let kind = match kind {
                                OutputKind::Out => Kind::Out,
                                OutputKind::Err => Kind::Err,
                                OutputKind::Command => Kind::Command,
                            };
                            run.doc.borrow_mut().write(&text, kind);
                        }
                        BuildEvent::Finished { ok, message } => {
                            run.state = if ok { State::Ok } else { State::Failed };
                            run.ended =
                                Some((clock(), run.started.elapsed().as_secs_f32() * 1000.0));
                            run.message = message;
                            failed |= !ok;
                        }
                        BuildEvent::Started { .. } => unreachable!(),
                    }
                }
            }
        }
        self.sync(tree);
        failed
    }

    fn latest_running(&self) -> Option<usize> {
        self.runs.iter().rposition(|r| r.state == State::Running)
    }

    /// Bring the window up to the runs: tabs, the selected view's tree and
    /// output, the empty state. Each frame (a tab chosen in the title).
    pub fn sync(&mut self, tree: &mut WidgetTree) {
        let ids = self.ids.get();
        let (Some(deck), Some(empty)) = (ids.deck, ids.empty) else {
            return;
        };
        if let Some(t) = self.tab.take()
            && t < self.runs.len()
        {
            self.selected = t;
        }
        if tree.is_hidden(empty) != !self.runs.is_empty() {
            tree.set_hidden(empty, !self.runs.is_empty());
            tree.set_hidden(deck, self.runs.is_empty());
            tree.set_needs_layout();
        }
        let tabs = (
            self.runs.iter().map(|r| r.view.clone()).collect::<Vec<_>>(),
            self.selected,
        );
        if let Some(bar) = ids.bar
            && tabs != self.shown_tabs
            && let Some(b) = tree.get_mut_quiet::<TabBar>(bar)
        {
            let items: Vec<TabItem> = tabs
                .0
                .iter()
                .map(|v| TabItem {
                    title: v.clone(),
                    ..Default::default()
                })
                .collect();
            let r = b.set_tabs(items, Some(self.selected));
            tree.invalidate(r);
            tree.set_needs_layout();
            self.shown_tabs = tabs;
        }
        for i in 0..self.runs.len() {
            if self.runs[i].widgets.is_none() {
                self.runs[i].widgets = Some(view_widgets(tree, deck, &self.runs[i].doc));
            }
            let (row, list, editor) = self.runs[i].widgets.unwrap();
            let shown = i == self.selected;
            if tree.is_hidden(row) == shown {
                tree.set_hidden(row, !shown);
                tree.set_needs_layout();
            }
            show_tree(tree, list, &self.runs[i]);
            crate::run::show_changes(tree, editor, &self.runs[i].doc);
        }
    }

    #[cfg(test)]
    fn rows(&self, tree: &mut WidgetTree) -> Vec<String> {
        let Some((_, list, _)) = self.runs.get(self.selected).and_then(|r| r.widgets) else {
            return Vec::new();
        };
        let v = tree.get_mut_quiet::<TreeView>(list).unwrap();
        (0..v.row_count())
            .map(|r| v.tree.nodes[v.node_at(r) as usize].name.to_string())
            .collect()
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
        ..Default::default()
    }
}

/// A `theme::SHELL` hairline across `parent` (down it if `vertical`).
fn hairline(tree: &mut WidgetTree, parent: WidgetId, vertical: bool) {
    let (w, h) = if vertical {
        (Dimension::length(1.0), Dimension::percent(1.0))
    } else {
        (Dimension::percent(1.0), Dimension::length(1.0))
    };
    tree.add_child(
        parent,
        Panel::new(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: w,
                height: h,
            },
            ..Default::default()
        })
        .background(theme::SHELL),
    );
}

/// A view: the steps' tree, a hairline, the output. Returns (its row,
/// the tree, the output's editor).
fn view_widgets(
    tree: &mut WidgetTree,
    deck: WidgetId,
    doc: &Rc<RefCell<ConsoleDoc>>,
) -> (WidgetId, WidgetId, WidgetId) {
    let row = tree.add_child(deck, Panel::new(fill(FlexDirection::Row)));
    let left = tree.add_child(
        row,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(380.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }),
    );
    // A long row shows in full under the mouse (D-230).
    let mut view = TreeView::new(FileTree {
        root: Default::default(),
        nodes: vec![root_node(Vec::new())],
    })
    .expanding();
    view.set_hide_root(true);
    let list = tree.add_child(left, view);
    hairline(tree, row, true);
    let right = tree.add_child(row, Panel::new(fill(FlexDirection::Column)));
    let styles = Rc::new(ConsoleStyles::new(doc.clone(), Default::default()));
    let editor = crate::run::console_editor(tree, right, styles);
    (row, list, editor)
}

fn root_node(children: Vec<u32>) -> Node {
    Node {
        name: "".into(),
        parent: 0,
        children,
        is_dir: true,
        depth: 0,
    }
}

/// The run's rows: "Sync app: finished at 10:22" and its total, then
/// each step and how long it took, each with its status icon.
fn show_tree(tree: &mut WidgetTree, list: WidgetId, run: &ViewRun) {
    let mut nodes = vec![root_node(vec![1])];
    let headline = match (&run.ended, run.state) {
        (Some((at, _)), State::Ok) => format!("{}: finished at {at}", run.title),
        (Some((at, _)), _) => match &run.message {
            Some(m) => format!("{}: failed at {at}: {m}", run.title),
            None => format!("{}: failed at {at}", run.title),
        },
        (None, _) => format!("{}: running…", run.title),
    };
    let total = run.ended.as_ref().map(|(_, ms)| duration(*ms));
    let mut names = vec![(headline, total, run.state)];
    for s in &run.steps {
        names.push((s.title.clone(), s.ms.map(duration), s.state));
    }
    let count = names.len() as u32;
    let mut icons = vec![None];
    let mut spans = vec![None];
    for (k, (name, time, state)) in names.into_iter().enumerate() {
        let (label, muted) = match time {
            Some(t) => {
                let label = format!("{name}  {t}");
                let muted = name.len()..label.len();
                (label, Some(muted))
            }
            None => (name, None),
        };
        nodes.push(Node {
            name: label.into(),
            parent: if k == 0 { 0 } else { 1 },
            children: if k == 0 {
                (2..=count).collect()
            } else {
                Vec::new()
            },
            is_dir: k == 0,
            depth: if k == 0 { 1 } else { 2 },
        });
        icons.push(Some(
            match state {
                State::Running => oxide_ui::icons::test_not_run(),
                State::Ok => oxide_ui::icons::test_passed(),
                State::Failed => oxide_ui::icons::test_error(),
            }
            .clone(),
        ));
        spans.push(muted.map(|m| {
            vec![(
                m,
                SpanStyle {
                    color: theme::TEXT_MUTED,
                    ..SpanStyle::default()
                },
            )]
        }));
    }
    let Some(v) = tree.get_mut_quiet::<TreeView>(list) else {
        return;
    };
    let same = v.tree.nodes.len() == nodes.len()
        && v.tree
            .nodes
            .iter()
            .zip(&nodes)
            .all(|(a, b)| a.name == b.name);
    if same {
        return;
    }
    v.set_tree(FileTree {
        root: Default::default(),
        nodes,
    });
    v.set_node_icons(icons);
    v.set_node_spans(spans);
    v.expand_all();
    let f = tree.frame(list);
    tree.invalidate(f);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run's events (D-252): its headline running, then each step with
    /// its time, then finished; output in the console; a failure says so;
    /// a new run of the same view replaces it.
    #[test]
    fn runs_show_their_steps_and_output() {
        let mut tree = WidgetTree::new();
        let mut b = Build::default();
        let w = b.tool_window();
        let content = (w.content)(&mut tree, &crate::WorkbenchHandle::default());
        tree.set_root(content);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((900.0, 300.0), 1.0, &mut text);
        let started = |title: &str| BuildEvent::Started {
            view: "Sync".into(),
            title: title.into(),
        };
        let failed = b.apply(
            &mut tree,
            vec![
                started("Sync app"),
                BuildEvent::Step {
                    id: 1,
                    title: "Getting toolchain version".into(),
                },
                BuildEvent::Output {
                    text: "tool --version\n".into(),
                    kind: OutputKind::Command,
                },
            ],
        );
        assert!(!failed);
        assert_eq!(
            b.rows(&mut tree),
            ["Sync app: running…", "Getting toolchain version"]
        );
        b.apply(
            &mut tree,
            vec![
                BuildEvent::StepDone {
                    id: 1,
                    ok: true,
                    ms: 20.0,
                },
                BuildEvent::Finished {
                    ok: true,
                    message: None,
                },
            ],
        );
        let rows = b.rows(&mut tree);
        assert!(rows[0].starts_with("Sync app: finished at "), "{rows:?}");
        assert_eq!(rows[1], "Getting toolchain version  20 ms");
        assert_eq!(b.runs[0].doc.borrow().text_from(0), "tool --version\n");
        // Again, failing: it replaces the run.
        let failed = b.apply(
            &mut tree,
            vec![
                started("Sync app"),
                BuildEvent::Finished {
                    ok: false,
                    message: Some("no manifest".into()),
                },
            ],
        );
        assert!(failed);
        assert_eq!(b.runs.len(), 1);
        let head = &b.rows(&mut tree)[0];
        assert!(
            head.contains("failed at") && head.contains(": no manifest"),
            "{head}"
        );
        assert_eq!(duration(2030.0), "2 sec, 30 ms");
    }
}
