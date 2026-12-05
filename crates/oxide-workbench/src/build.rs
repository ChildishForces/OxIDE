//! The Build tool window (D-252), IntelliJ's Build view, at the bottom: a
//! tab per kind of run (a profile's project sync is "Sync"), each showing
//! its last run as a tree of steps on the left (a status icon, the step,
//! how long it took) and its tools' output on the right, as the Run
//! window's console. Profiles report runs as [`BuildEvent`]s from their
//! background tasks; nothing here names a tool.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;

use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{
    Axis, ContextMenu, IconBar, Label, MenuEntry, MenuRow, Panel, Side, SplitOptions, TabBar,
    TabItem,
};
use oxide_ui::kit::{Action, WidgetId, WidgetTree};
use oxide_ui::theme;
use oxide_ui::tree::{FileTree, Node, TreeView};

use crate::builds::{BuildFix, BuildMessage, Severity};
use crate::console::{ConsoleDoc, ConsoleStyles, Kind};
use crate::profile::{BuildEvent, OutputKind};
use crate::{Anchor, ToolWindow};
use std::path::PathBuf;

/// Files' icons, by name.
pub type IconFor = Rc<dyn Fn(&str) -> oxide_render::Icon>;

/// How a step or run stands.
#[derive(Clone, Copy, Debug, PartialEq)]
enum State {
    Running,
    Ok,
    Failed,
    /// A step that didn't run: turned off (D-1061).
    Skipped,
}

#[derive(Clone, Debug)]
struct Step {
    id: u32,
    title: String,
    state: State,
    ms: Option<f32>,
    /// When it started, then when it ended (local, D-253).
    at: String,
    /// Its own output (D-1057), shown when it's selected.
    output: Vec<(String, Kind)>,
}

/// What a node of a run's tree shows in the output side when selected
/// (D-635, D-1057): a compiler message's text, or a step's output.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Detail {
    Message(usize),
    Step(usize),
}

/// A view's widgets: its row, the steps' tree, the output, the output's
/// controls and the run's (on the left), and their clicks.
#[derive(Clone)]
struct ViewWidgets {
    row: WidgetId,
    list: WidgetId,
    editor: WidgetId,
    clicks: Rc<RefCell<Vec<usize>>>,
    bar: WidgetId,
    run_clicks: Rc<RefCell<Vec<usize>>>,
    run_bar: WidgetId,
    /// The tree's node selected, and nodes opened (double-click, Enter).
    selected_node: Rc<Cell<Option<u32>>>,
    opened: Rc<RefCell<Vec<u32>>>,
    /// The selected message's own text (D-635), in place of the whole
    /// output while a message is selected, as IntelliJ's build view.
    detail_editor: WidgetId,
    detail_doc: Rc<RefCell<ConsoleDoc>>,
}

/// Apply Fix's open menu: its overlay, the row chosen, the fixes.
type FixMenu = (WidgetId, Rc<Cell<Option<usize>>>, Vec<BuildFix>);

/// The run's controls, on the left (D-254), IntelliJ's build view's.
const RERUN: usize = 0;
const STOP: usize = 1;
const EXPAND_ALL: usize = 2;
const COLLAPSE_ALL: usize = 3;
/// The selected message's fix (D-614).
const APPLY_FIX: usize = 4;

/// The output's controls, on the right (D-253), IntelliJ's console's.
const SOFT_WRAP: usize = 0;
const SCROLL_TO_END: usize = 1;
const CLEAR_ALL: usize = 2;

/// A view's last run, and the widgets showing it once built.
struct ViewRun {
    view: String,
    title: String,
    steps: Vec<Step>,
    started: Instant,
    state: State,
    /// When it started (local date and time).
    at: String,
    /// When it ended (local date and time) and how long it took.
    ended: Option<(String, f32)>,
    message: Option<String>,
    doc: Rc<RefCell<ConsoleDoc>>,
    widgets: Option<ViewWidgets>,
    /// What runs it again and stops it (D-254).
    rerun: Option<Action>,
    stop: Option<Action>,
    /// A build's compiler messages (D-614), and what each node of the
    /// tree shows when selected (a message's text, a step's output).
    messages: Vec<BuildMessage>,
    node_messages: Vec<Option<Detail>>,
    /// The message or step whose text the output shows (D-635), if one
    /// is selected.
    detail: Option<Detail>,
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
    /// Tabs closed in the title (their indexes; D-255).
    closed: Rc<RefCell<Vec<usize>>>,
    /// Tabs dragged to a new place: from, to (D-344).
    moved: Rc<RefCell<Vec<(usize, usize)>>>,
    runs: Vec<ViewRun>,
    selected: usize,
    /// The tabs as last shown (views, selected), to set them only when
    /// they change.
    shown_tabs: (Vec<String>, usize),
    /// Rerun or Stop clicked: the actions for the workbench to perform.
    actions: Vec<Action>,
    /// Messages opened (their file, 0-based line and column) and fixes
    /// chosen, for the workbench (D-614).
    opens: Vec<(PathBuf, usize, usize)>,
    fixes: Vec<BuildFix>,
    /// Apply Fix's menu of a message's fixes, while open (D-635): the
    /// overlay, the row chosen, and the fixes.
    fix_menu: Option<FixMenu>,
    /// Files' icons, by name (the workbench's, as the Project tree's).
    pub icon_for: Option<IconFor>,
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

/// Now, local, as `24/11/2026 00:50:12` (D-253).
fn clock() -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    let offset = oxide_ui::local_utc_offset();
    let secs = (now + offset as i64).rem_euclid(86_400);
    format!(
        "{} {:02}:{:02}:{:02}",
        oxide_git::date_of(now, offset),
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

impl Build {
    pub fn tool_window(&self) -> ToolWindow {
        let (ids, bar_ids, tab) = (self.ids.clone(), self.ids.clone(), self.tab.clone());
        let closed = self.closed.clone();
        let moved = self.moved.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: "build".into(),
            title: "Build".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_build().clone()),
            stripe_label: "B".into(),
            keys: None,
            open: false,
            title_widget: None,
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let (t, c, m) = (tab.clone(), closed.clone(), moved.clone());
                let bar = tree.add(
                    TabBar::new()
                        .inline()
                        .small()
                        .on_select(move |_, i| t.set(Some(i)))
                        .on_close(move |_, i| c.borrow_mut().push(i))
                        .on_reorder(move |_, a, b| m.borrow_mut().push((a, b))),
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
                        .color(theme::TEXT_MUTED)
                        // In the middle, as the Find window's hint.
                        .with_style(Style {
                            margin: oxide_ui::kit::taffy::Rect {
                                left: LengthPercentageAuto::auto(),
                                right: LengthPercentageAuto::auto(),
                                top: LengthPercentageAuto::auto(),
                                bottom: LengthPercentageAuto::auto(),
                            },
                            ..Default::default()
                        }),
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
                BuildEvent::Started {
                    view,
                    title,
                    rerun,
                    stop,
                } => {
                    let doc: Rc<RefCell<ConsoleDoc>> = Rc::default();
                    let run = ViewRun {
                        view: view.clone(),
                        title,
                        steps: Vec::new(),
                        started: Instant::now(),
                        at: clock(),
                        state: State::Running,
                        ended: None,
                        message: None,
                        doc,
                        widgets: None,
                        rerun,
                        stop,
                        messages: Vec::new(),
                        node_messages: Vec::new(),
                        detail: None,
                    };
                    let i = match self.runs.iter().position(|r| r.view == view) {
                        Some(i) => {
                            if let Some(w) = &self.runs[i].widgets {
                                tree.remove(w.row);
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
                            at: clock(),
                            output: Vec::new(),
                        }),
                        BuildEvent::StepSkipped { id, title } => run.steps.push(Step {
                            id,
                            title,
                            state: State::Skipped,
                            ms: None,
                            at: clock(),
                            output: Vec::new(),
                        }),
                        BuildEvent::StepDone { id, ok, ms } => {
                            if let Some(s) = run.steps.iter_mut().find(|s| s.id == id) {
                                s.state = if ok { State::Ok } else { State::Failed };
                                s.ms = Some(ms);
                                s.at = clock();
                            }
                        }
                        BuildEvent::Output { text, kind } => {
                            let kind = match kind {
                                OutputKind::Out => Kind::Out,
                                OutputKind::Err => Kind::Err,
                                OutputKind::Command => Kind::Command,
                            };
                            run.doc.borrow_mut().write(&text, kind);
                            // The step running's own (the last that is),
                            // and the output side's while it's shown.
                            if let Some(k) =
                                run.steps.iter().rposition(|s| s.state == State::Running)
                            {
                                run.steps[k].output.push((text.clone(), kind));
                                if run.detail == Some(Detail::Step(k))
                                    && let Some(w) = &run.widgets
                                {
                                    w.detail_doc.borrow_mut().write(&text, kind);
                                }
                            }
                        }
                        BuildEvent::Finished { ok, message } => {
                            run.state = if ok { State::Ok } else { State::Failed };
                            run.ended =
                                Some((clock(), run.started.elapsed().as_secs_f32() * 1000.0));
                            run.message = message;
                            failed |= !ok;
                        }
                        BuildEvent::Message(m) => run.messages.push(m),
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
        self.poll_fix_menu(tree);
        let ids = self.ids.get();
        let (Some(deck), Some(empty)) = (ids.deck, ids.empty) else {
            return;
        };
        if let Some(t) = self.tab.take()
            && t < self.runs.len()
        {
            self.selected = t;
        }
        // Tabs dragged to a new place (D-344).
        let moved: Vec<(usize, usize)> = self.moved.borrow_mut().drain(..).collect();
        for (from, to) in moved {
            self.selected = crate::editors::move_tab(&mut self.runs, Some(self.selected), from, to)
                .unwrap_or(0);
        }
        // Closed tabs (D-255): their runs and views go.
        let mut closed: Vec<usize> = self.closed.borrow_mut().drain(..).collect();
        closed.sort_unstable();
        closed.dedup();
        for &i in closed.iter().rev() {
            if i >= self.runs.len() {
                continue;
            }
            let run = self.runs.remove(i);
            if let Some(w) = run.widgets {
                tree.remove(w.row);
                tree.set_needs_layout();
            }
            if self.selected > i || self.selected >= self.runs.len() {
                self.selected = self.selected.saturating_sub(1);
            }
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
            let w = self.runs[i].widgets.clone().unwrap();
            let shown = i == self.selected;
            if tree.is_hidden(w.row) == shown {
                tree.set_hidden(w.row, !shown);
                tree.set_needs_layout();
            }
            if let Some(nodes) = show_tree(tree, w.list, &self.runs[i], self.icon_for.as_deref()) {
                self.runs[i].node_messages = nodes;
            }
            self.show_detail(tree, i, &w);
            // A message opened: its place in the editor (D-614).
            let opened: Vec<u32> = w.opened.borrow_mut().drain(..).collect();
            for n in opened {
                if let Some(m) = self.message_at(i, n)
                    && let Some(f) = &m.file
                {
                    self.opens.push((f.clone(), m.line, m.col));
                }
            }
            let clicks: Vec<usize> = w.clicks.borrow_mut().drain(..).collect();
            for c in clicks {
                self.control(tree, i, &w, c);
            }
            let clicks: Vec<usize> = w.run_clicks.borrow_mut().drain(..).collect();
            for c in clicks {
                self.run_control(tree, i, &w, c);
            }
            // Rerun while it isn't running, Stop while it is.
            let run = &self.runs[i];
            let running = run.state == State::Running;
            let fixable = w
                .selected_node
                .get()
                .and_then(|n| self.message_at(i, n))
                .is_some_and(|m| !m.fixes.is_empty());
            let run = &self.runs[i];
            let can = [
                (RERUN, run.rerun.is_some() && !running),
                (STOP, run.stop.is_some() && running),
                (APPLY_FIX, fixable),
            ];
            if let Some(b) = tree.get_mut_quiet::<IconBar>(w.run_bar) {
                let rects: Vec<_> = can
                    .iter()
                    .filter_map(|&(k, on)| b.set_enabled(k, on))
                    .collect();
                for r in rects {
                    tree.invalidate(r);
                }
            }
            crate::run::show_changes(tree, w.editor, &self.runs[i].doc);
        }
    }

    /// The output side (D-635): a selected message's own text, else the
    /// whole output, as IntelliJ's build view shows a node's details.
    fn show_detail(&mut self, tree: &mut WidgetTree, i: usize, w: &ViewWidgets) {
        let detail = w.selected_node.get().and_then(|n| {
            let run = &self.runs[i];
            (*run.node_messages.get(n as usize)?).filter(|d| match d {
                Detail::Message(m) => *m < run.messages.len(),
                Detail::Step(k) => *k < run.steps.len(),
            })
        });
        if detail == self.runs[i].detail {
            // A running step's output as it comes (D-1057).
            crate::run::show_changes(tree, w.detail_editor, &w.detail_doc);
            return;
        }
        self.runs[i].detail = detail;
        match detail {
            Some(Detail::Message(m)) => {
                let mut doc = w.detail_doc.borrow_mut();
                doc.clear();
                let text = &self.runs[i].messages[m].rendered;
                doc.write_bytes(text.trim_end().as_bytes(), Kind::Out);
                doc.write("\n", Kind::Out);
            }
            Some(Detail::Step(k)) => {
                let mut doc = w.detail_doc.borrow_mut();
                doc.clear();
                for (text, kind) in &self.runs[i].steps[k].output {
                    doc.write(text, *kind);
                }
            }
            None => {}
        }
        crate::run::show_changes(tree, w.detail_editor, &w.detail_doc);
        let (show, hide) = match detail {
            Some(_) => (w.detail_editor, w.editor),
            None => (w.editor, w.detail_editor),
        };
        tree.set_hidden(show, false);
        tree.set_hidden(hide, true);
        tree.set_needs_layout();
        let f = tree.frame(show);
        tree.invalidate(f);
    }

    /// The editor the output side shows now (a message's, or the whole
    /// output's).
    fn shown_editor(&self, i: usize, w: &ViewWidgets) -> WidgetId {
        if self.runs[i].detail.is_some() {
            w.detail_editor
        } else {
            w.editor
        }
    }

    /// Apply Fix's menu (D-635): the row chosen applies that fix.
    fn poll_fix_menu(&mut self, tree: &mut WidgetTree) {
        let Some((menu, chosen, fixes)) = self.fix_menu.take() else {
            return;
        };
        match chosen.get() {
            Some(k) => {
                tree.close_overlay(menu);
                self.fixes.extend(fixes.get(k).cloned());
            }
            None if tree.is_overlay(menu) => self.fix_menu = Some((menu, chosen, fixes)),
            None => {}
        }
    }

    /// Rerun or Stop clicked (D-254): their actions, for the workbench.
    pub fn take_actions(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// Messages opened since the last call (D-614): where to go.
    pub fn take_opens(&mut self) -> Vec<(PathBuf, usize, usize)> {
        std::mem::take(&mut self.opens)
    }

    /// Fixes chosen since the last call (D-614), to apply.
    pub fn take_fixes(&mut self) -> Vec<BuildFix> {
        std::mem::take(&mut self.fixes)
    }

    /// The message run `i`'s tree shows at `node`, if it's one.
    fn message_at(&self, i: usize, node: u32) -> Option<&BuildMessage> {
        let run = self.runs.get(i)?;
        match (*run.node_messages.get(node as usize)?)? {
            Detail::Message(m) => run.messages.get(m),
            Detail::Step(_) => None,
        }
    }

    /// The run's controls (D-254): Rerun and Stop (the profile's actions),
    /// Expand All, Collapse All.
    fn run_control(&mut self, tree: &mut WidgetTree, i: usize, w: &ViewWidgets, c: usize) {
        let run = &self.runs[i];
        match c {
            APPLY_FIX => {
                let fixes = w
                    .selected_node
                    .get()
                    .and_then(|n| self.message_at(i, n))
                    .map(|m| m.fixes.clone())
                    .unwrap_or_default();
                match fixes.len() {
                    0 => {}
                    1 => self.fixes.extend(fixes),
                    // Several: choose one, under the button (D-635).
                    _ => {
                        if let Some((m, ..)) = self.fix_menu.take() {
                            tree.close_overlay(m);
                        }
                        let at = tree
                            .get_mut_quiet::<IconBar>(w.run_bar)
                            .map(|b| b.button_rect(APPLY_FIX))
                            .unwrap_or_default();
                        let entries = fixes
                            .iter()
                            .enumerate()
                            .map(|(k, f)| {
                                MenuEntry::Item(MenuRow {
                                    icon: (k == 0)
                                        .then(|| oxide_ui::icons::quickfix_bulb().clone()),
                                    ..MenuRow::new(f.title.clone(), k)
                                })
                            })
                            .collect();
                        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
                        let menu =
                            ContextMenu::show(tree, entries, (at.x + at.w, at.y), chosen.clone());
                        self.fix_menu = Some((menu, chosen, fixes));
                    }
                }
            }
            RERUN => self.actions.extend(run.rerun.clone()),
            STOP => self.actions.extend(run.stop.clone()),
            EXPAND_ALL | COLLAPSE_ALL => {
                if let Some(v) = tree.get_mut_quiet::<TreeView>(w.list) {
                    if c == EXPAND_ALL {
                        v.expand_all();
                    } else {
                        v.collapse_all();
                    }
                }
                let f = tree.frame(w.list);
                tree.invalidate(f);
            }
            _ => {}
        }
    }

    /// The output's controls (D-253): Soft-Wrap (a toggle), Scroll to
    /// End, Clear All.
    fn control(&mut self, tree: &mut WidgetTree, i: usize, w: &ViewWidgets, c: usize) {
        let editor = self.shown_editor(i, w);
        match c {
            SOFT_WRAP => {
                let on = tree
                    .get_mut_quiet::<oxide_editor::EditorView>(editor)
                    .map(|e| {
                        let on = !e.soft_wrap();
                        e.set_soft_wrap(on);
                        on
                    })
                    .unwrap_or(false);
                // Both consoles wrap alike.
                let other = if editor == w.editor {
                    w.detail_editor
                } else {
                    w.editor
                };
                if let Some(e) = tree.get_mut_quiet::<oxide_editor::EditorView>(other) {
                    e.set_soft_wrap(on);
                }
                let f = tree.frame(editor);
                tree.invalidate(f);
                tree.set_needs_layout();
                if let Some(r) = tree
                    .get_mut_quiet::<IconBar>(w.bar)
                    .and_then(|b| b.set_on(SOFT_WRAP, on))
                {
                    tree.invalidate(r);
                }
            }
            SCROLL_TO_END => crate::run::scroll_to_end(tree, editor),
            CLEAR_ALL => self.runs[i].doc.borrow_mut().clear(),
            _ => {}
        }
    }

    #[cfg(test)]
    fn details(&self, tree: &mut WidgetTree) -> Vec<Vec<String>> {
        let Some(w) = self.runs.get(self.selected).and_then(|r| r.widgets.clone()) else {
            return Vec::new();
        };
        let v = tree.get_mut_quiet::<TreeView>(w.list).unwrap();
        (0..v.row_count())
            .map(|r| {
                v.node_details()[v.node_at(r) as usize]
                    .clone()
                    .unwrap_or_default()
            })
            .collect()
    }

    #[cfg(test)]
    fn rows(&self, tree: &mut WidgetTree) -> Vec<String> {
        let Some(w) = self.runs.get(self.selected).and_then(|r| r.widgets.clone()) else {
            return Vec::new();
        };
        let v = tree.get_mut_quiet::<TreeView>(w.list).unwrap();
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
pub(crate) fn hairline(tree: &mut WidgetTree, parent: WidgetId, vertical: bool) {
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

/// A view: the steps' tree and the output side by side, the divider
/// between them dragged to resize (D-253); the output's controls in a
/// strip down its right, as IntelliJ's console's.
fn view_widgets(
    tree: &mut WidgetTree,
    deck: WidgetId,
    doc: &Rc<RefCell<ConsoleDoc>>,
) -> ViewWidgets {
    let row = tree.add_child(deck, Panel::new(fill(FlexDirection::Row)));
    // The run's controls down the left (D-254), then the tree.
    let left = tree.add(Panel::new(fill(FlexDirection::Row)));
    let run_side = tree.add_child(left, Panel::new(side_style()));
    let run_clicks: Rc<RefCell<Vec<usize>>> = Rc::default();
    let rc = run_clicks.clone();
    let mut run_bar = IconBar::new(vec![
        (oxide_ui::icons::run_rerun().clone(), "Rerun".into()),
        (oxide_ui::icons::run_stop().clone(), "Stop".into()),
        (
            oxide_ui::icons::general_expand_all().clone(),
            "Expand All".into(),
        ),
        (
            oxide_ui::icons::general_collapse_all().clone(),
            "Collapse All".into(),
        ),
        (oxide_ui::icons::quickfix_bulb().clone(), "Apply Fix".into()),
    ])
    .vertical()
    .groups(&[2, 2, 1])
    .on_click(move |_, i| rc.borrow_mut().push(i));
    run_bar.set_enabled(RERUN, false);
    run_bar.set_enabled(STOP, false);
    run_bar.set_enabled(APPLY_FIX, false);
    let run_bar = tree.add_child(run_side, run_bar);
    hairline(tree, left, true);
    let left_list = tree.add_child(left, Panel::new(fill(FlexDirection::Column)));
    // A long row shows in full under the mouse (D-230).
    let selected_node: Rc<Cell<Option<u32>>> = Rc::default();
    let opened: Rc<RefCell<Vec<u32>>> = Rc::default();
    let (sn, op) = (selected_node.clone(), opened.clone());
    let mut view = TreeView::new(FileTree {
        root: Default::default(),
        nodes: vec![root_node(Vec::new())],
        mounts: Vec::new(),
    })
    .expanding()
    .on_select(move |_, n| sn.set(Some(n)))
    .on_open_node(move |_, n| op.borrow_mut().push(n));
    view.set_hide_root(true);
    // As much room above and below the rows as beside a selected one's
    // highlight (4 px; the highlight's own 1 px inset included, D-258).
    view.set_inset_top(3.0);
    view.set_inset_bottom(3.0);
    let list = tree.add_child(left_list, view);
    let right = tree.add(Panel::new(fill(FlexDirection::Row)));
    let styles = Rc::new(ConsoleStyles::new(doc.clone(), Default::default()));
    let output = tree.add_child(right, Panel::new(fill(FlexDirection::Column)));
    let editor = crate::run::console_editor(tree, output, styles);
    // A selected message's own text (D-635), shown in its place.
    let detail_doc: Rc<RefCell<ConsoleDoc>> = Rc::default();
    let detail_styles = Rc::new(ConsoleStyles::new(detail_doc.clone(), Default::default()));
    let detail_editor = crate::run::console_editor(tree, output, detail_styles);
    tree.set_hidden(detail_editor, true);
    hairline(tree, right, true);
    let side = tree.add_child(right, Panel::new(side_style()));
    let clicks: Rc<RefCell<Vec<usize>>> = Rc::default();
    let c = clicks.clone();
    let bar = tree.add_child(
        side,
        IconBar::new(vec![
            (oxide_ui::icons::soft_wrap().clone(), "Soft-Wrap".into()),
            (
                oxide_ui::icons::general_scroll_down().clone(),
                "Scroll to End".into(),
            ),
            (
                oxide_ui::icons::general_delete().clone(),
                "Clear All".into(),
            ),
        ])
        .vertical()
        .groups(&[2, 1])
        .on_click(move |_, i| c.borrow_mut().push(i)),
    );
    oxide_ui::kit::widgets::split(
        tree,
        row,
        left,
        right,
        SplitOptions {
            min: 160.0,
            // A hairline, grabbed a little either side (D-236).
            line: theme::SHELL.into(),
            grab: 10.0,
            ..SplitOptions::new(Axis::Horizontal, Side::Leading, 460.0)
        },
    );
    ViewWidgets {
        row,
        list,
        editor,
        clicks,
        bar,
        run_clicks,
        run_bar,
        selected_node,
        opened,
        detail_editor,
        detail_doc,
    }
}

/// A side strip of icons' box.
fn side_style() -> Style {
    let px = oxide_ui::kit::taffy::LengthPercentage::length;
    Style {
        flex_shrink: 0.0,
        padding: oxide_ui::kit::taffy::Rect {
            left: px(2.0),
            right: px(2.0),
            top: px(2.0),
            bottom: px(0.0),
        },
        ..Default::default()
    }
}

fn root_node(children: Vec<u32>) -> Node {
    Node {
        name: "".into(),
        parent: 0,
        children,
        is_dir: true,
        depth: 0,
        kind: None,
        unloaded: false,
        member: None,
        nested: false,
    }
}

/// The run's rows: "Sync app: finished" (or running, or failed and why),
/// then each step, each with its status icon; at each row's right end
/// when it ended (or started, while running) and how long it took
/// (D-253). Then a build's messages (D-614), under their files as
/// IntelliJ's build view has them: each file (its path in the project),
/// then its messages with their line. Returns each node's message, when
/// the tree was set again.
fn show_tree(
    tree: &mut WidgetTree,
    list: WidgetId,
    run: &ViewRun,
    icon_for: Option<&dyn Fn(&str) -> oxide_render::Icon>,
) -> Option<Vec<Option<Detail>>> {
    let headline = match (&run.ended, run.state) {
        (Some(_), State::Ok) => match &run.message {
            // Steps that failed and it went on (D-1061).
            Some(m) => format!("{}: finished, {m}", run.title),
            None => format!("{}: finished", run.title),
        },
        (Some(_), _) => match &run.message {
            Some(m) => format!("{}: failed: {m}", run.title),
            None => format!("{}: failed", run.title),
        },
        (None, _) => format!("{}: running…", run.title),
    };
    let head_details = match &run.ended {
        Some((at, ms)) => vec![at.clone(), duration(*ms)],
        None => vec![run.at.clone(), String::new()],
    };
    let state_icon = |state: State| {
        match state {
            State::Running => oxide_ui::icons::test_not_run(),
            State::Skipped => oxide_ui::icons::test_ignored(),
            State::Ok => oxide_ui::icons::test_passed(),
            State::Failed => oxide_ui::icons::test_error(),
        }
        .clone()
    };
    let severity_icon = |s: Severity| {
        match s {
            Severity::Error => oxide_ui::icons::problem_error(),
            _ => oxide_ui::icons::problem_warning(),
        }
        .clone()
    };
    let mut nodes = vec![root_node(vec![1])];
    let mut icons = vec![None];
    let mut details = vec![None];
    let mut messages: Vec<Option<Detail>> = vec![None];
    let mut add = |nodes: &mut Vec<Node>,
                   parent: u32,
                   name: String,
                   icon: oxide_render::Icon,
                   cols: Vec<String>,
                   message: Option<Detail>|
     -> u32 {
        let id = nodes.len() as u32;
        let depth = nodes[parent as usize].depth + 1;
        nodes.push(Node {
            name: name.into(),
            parent,
            children: Vec::new(),
            is_dir: false,
            depth,
            kind: None,
            unloaded: false,
            member: None,
            nested: false,
        });
        nodes[parent as usize].children.push(id);
        nodes[parent as usize].is_dir = true;
        icons.push(Some(icon));
        details.push(Some(cols));
        messages.push(message);
        id
    };
    // The headline's node (1) under the hidden root (0).
    nodes[0].children.clear();
    let head = add(
        &mut nodes,
        0,
        headline,
        state_icon(run.state),
        head_details,
        None,
    );
    nodes[head as usize].is_dir = true;
    for (k, s) in run.steps.iter().enumerate() {
        let time = if s.state == State::Skipped {
            "skipped".to_string()
        } else {
            s.ms.map(duration).unwrap_or_default()
        };
        add(
            &mut nodes,
            head,
            s.title.clone(),
            state_icon(s.state),
            vec![s.at.clone(), time],
            Some(Detail::Step(k)),
        );
    }
    // Files in the order their first message came, then messages with no
    // file.
    let mut files: Vec<(&std::path::Path, u32)> = Vec::new();
    for (k, m) in run.messages.iter().enumerate() {
        let parent = match &m.file {
            Some(f) => match files.iter().find(|(p, _)| *p == f.as_path()) {
                Some((_, id)) => *id,
                None => {
                    let shown = f.file_name().map_or_else(
                        || f.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    );
                    let icon = match icon_for {
                        Some(i) => i(&shown),
                        None => oxide_ui::icons::for_file(&shown).clone(),
                    };
                    let id = add(
                        &mut nodes,
                        head,
                        shown,
                        icon,
                        vec![String::new(), String::new()],
                        None,
                    );
                    files.push((f.as_path(), id));
                    id
                }
            },
            None => head,
        };
        let at = if m.file.is_some() {
            format!(":{}", m.line + 1)
        } else {
            String::new()
        };
        add(
            &mut nodes,
            parent,
            m.title.clone(),
            severity_icon(m.severity),
            vec![String::new(), at],
            Some(Detail::Message(k)),
        );
    }
    // A file's count of messages after its name.
    for (_, id) in &files {
        let n = nodes[*id as usize].children.len();
        let name = format!(
            "{}  {}",
            nodes[*id as usize].name,
            if n == 1 {
                "1 problem".to_string()
            } else {
                format!("{n} problems")
            }
        );
        nodes[*id as usize].name = name.into();
    }
    let v = tree.get_mut_quiet::<TreeView>(list)?;
    let same = v.tree.nodes.len() == nodes.len()
        && v.tree
            .nodes
            .iter()
            .zip(&nodes)
            .all(|(a, b)| a.name == b.name)
        && v.node_details() == details.as_slice();
    if same {
        return None;
    }
    v.set_tree(FileTree {
        root: Default::default(),
        nodes,
        mounts: Vec::new(),
    });
    v.set_node_icons(icons);
    v.set_node_details(details);
    v.expand_all();
    let f = tree.frame(list);
    tree.invalidate(f);
    Some(messages)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A step selected shows its own output (D-1057), as IntelliJ's
    /// build view shows a task's, and keeps up with it while it runs;
    /// the headline shows the whole output again.
    #[test]
    fn a_selected_step_shows_its_own_output() {
        let mut tree = WidgetTree::new();
        let mut b = Build::default();
        let w = b.tool_window();
        let content = (w.content)(&mut tree, &crate::WorkbenchHandle::default());
        tree.set_root(content);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((900.0, 300.0), 1.0, &mut text);
        let out = |t: &str| BuildEvent::Output {
            text: t.into(),
            kind: OutputKind::Out,
        };
        b.apply(
            &mut tree,
            vec![
                BuildEvent::Started {
                    view: crate::builds::VIEW.into(),
                    title: "Release".into(),
                    rerun: None,
                    stop: None,
                },
                BuildEvent::Step {
                    id: 0,
                    title: "Build".into(),
                },
                out("compiling\n"),
                BuildEvent::StepDone {
                    id: 0,
                    ok: true,
                    ms: 1200.0,
                },
                BuildEvent::Step {
                    id: 1,
                    title: "Sign".into(),
                },
                out("signing\n"),
            ],
        );
        assert_eq!(b.rows(&mut tree), ["Release: running…", "Build", "Sign"]);
        let w = b.runs[0].widgets.clone().unwrap();
        let node = |tree: &mut WidgetTree, r: usize| {
            tree.get_mut_quiet::<TreeView>(w.list).unwrap().node_at(r)
        };
        let shown = |tree: &mut WidgetTree, id| {
            tree.get_mut_quiet::<oxide_editor::EditorView>(id)
                .unwrap()
                .buffer
                .text()
        };
        let sign = node(&mut tree, 2);
        w.selected_node.set(Some(sign));
        b.sync(&mut tree);
        assert!(!tree.is_hidden(w.detail_editor) && tree.is_hidden(w.editor));
        assert_eq!(shown(&mut tree, w.detail_editor), "signing\n");
        // More of it while it's shown.
        b.apply(&mut tree, vec![out("signed\n")]);
        assert_eq!(shown(&mut tree, w.detail_editor), "signing\nsigned\n");
        // The other step: its own.
        let build = node(&mut tree, 1);
        w.selected_node.set(Some(build));
        b.sync(&mut tree);
        assert_eq!(shown(&mut tree, w.detail_editor), "compiling\n");
        // The headline: everything.
        let head = node(&mut tree, 0);
        w.selected_node.set(Some(head));
        b.sync(&mut tree);
        assert!(tree.is_hidden(w.detail_editor) && !tree.is_hidden(w.editor));
        assert_eq!(shown(&mut tree, w.editor), "compiling\nsigning\nsigned\n");
    }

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
            rerun: Some(Action::new("test.rerun")),
            stop: Some(Action::new("test.stop")),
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
        assert_eq!(b.details(&mut tree)[1][1], "", "no time yet");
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
        assert_eq!(rows, ["Sync app: finished", "Getting toolchain version"]);
        let details = b.details(&mut tree);
        assert_eq!(details[1][1], "20 ms");
        // The date and time, `24/11/2026 00:50:12`.
        assert_eq!(details[0][0].len(), 19, "{details:?}");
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
        assert_eq!(head, "Sync app: failed: no manifest");
        assert_eq!(duration(2030.0), "2 sec, 30 ms");
        // Rerun and Stop hand the run's actions to the workbench (D-254).
        let w = b.runs[0].widgets.clone().unwrap();
        w.run_clicks.borrow_mut().extend([RERUN, STOP]);
        b.sync(&mut tree);
        assert_eq!(
            b.take_actions(),
            [Action::new("test.rerun"), Action::new("test.stop")]
        );
        assert!(b.take_actions().is_empty(), "once");
        // Its tab closed (D-255): the run goes, nothing to show again.
        b.closed.borrow_mut().push(0);
        b.sync(&mut tree);
        assert!(b.runs.is_empty());
        let empty = b.ids.get().empty.unwrap();
        assert!(!tree.is_hidden(empty));
    }

    /// A build's messages (D-614): under their files with their lines;
    /// opening one asks for its place, and Apply Fix for its fix once it's
    /// selected.
    #[test]
    fn build_messages_group_by_file_open_and_fix() {
        let mut tree = WidgetTree::new();
        let mut b = Build::default();
        let w = b.tool_window();
        let content = (w.content)(&mut tree, &crate::WorkbenchHandle::default());
        tree.set_root(content);
        let mut text = oxide_render::TextSystem::new();
        tree.layout((900.0, 300.0), 1.0, &mut text);
        let message = |file: &str, line: usize, title: &str, fix: bool| {
            BuildEvent::Message(BuildMessage {
                severity: Severity::Error,
                title: title.into(),
                file: Some(PathBuf::from(file)),
                line,
                col: 4,
                rendered: format!("error: {title}"),
                fixes: match (fix, line) {
                    (false, _) => Vec::new(),
                    (true, 9) => vec![
                        BuildFix {
                            title: "use a".into(),
                            edits: Vec::new(),
                        },
                        BuildFix {
                            title: "use b".into(),
                            edits: Vec::new(),
                        },
                    ],
                    (true, _) => vec![BuildFix {
                        title: "use s".into(),
                        edits: Vec::new(),
                    }],
                },
            })
        };
        b.apply(
            &mut tree,
            vec![
                BuildEvent::Started {
                    view: crate::builds::VIEW.into(),
                    title: "Build app".into(),
                    rerun: None,
                    stop: None,
                },
                message("/p/src/main.rs", 3, "error: one", true),
                message("/p/src/lib.rs", 0, "error: two", false),
                message("/p/src/main.rs", 9, "error: three", true),
                BuildEvent::Finished {
                    ok: false,
                    message: Some("3 errors".into()),
                },
            ],
        );
        assert_eq!(
            b.rows(&mut tree),
            [
                "Build app: failed: 3 errors",
                "main.rs  2 problems",
                "error: one",
                "error: three",
                "lib.rs  1 problem",
                "error: two",
            ]
        );
        assert_eq!(b.details(&mut tree)[2][1], ":4");
        let w = b.runs[0].widgets.clone().unwrap();
        let v = tree.get_mut_quiet::<TreeView>(w.list).unwrap();
        let node = |v: &TreeView, r: usize| v.node_at(r);
        let (one, two) = (node(v, 2), node(v, 5));
        // Opened: its place.
        w.opened.borrow_mut().push(two);
        b.sync(&mut tree);
        assert_eq!(b.take_opens(), [(PathBuf::from("/p/src/lib.rs"), 0, 4)]);
        // Apply Fix: only for a selected message with a fix.
        w.selected_node.set(Some(two));
        w.run_clicks.borrow_mut().push(APPLY_FIX);
        b.sync(&mut tree);
        assert!(b.take_fixes().is_empty());
        w.selected_node.set(Some(one));
        w.run_clicks.borrow_mut().push(APPLY_FIX);
        b.sync(&mut tree);
        assert_eq!(b.take_fixes()[0].title, "use s");
        // A selected message's own text in place of the whole output
        // (D-635).
        let shown = |tree: &mut WidgetTree, id| {
            tree.get_mut_quiet::<oxide_editor::EditorView>(id)
                .unwrap()
                .buffer
                .text()
        };
        assert!(!tree.is_hidden(w.detail_editor) && tree.is_hidden(w.editor));
        assert_eq!(shown(&mut tree, w.detail_editor), "error: error: one\n");
        w.selected_node.set(Some(node(
            tree.get_mut_quiet::<TreeView>(w.list).unwrap(),
            0,
        )));
        b.sync(&mut tree);
        assert!(tree.is_hidden(w.detail_editor) && !tree.is_hidden(w.editor));
        // Several fixes: Apply Fix offers them, the one chosen applies.
        let three = node(tree.get_mut_quiet::<TreeView>(w.list).unwrap(), 3);
        w.selected_node.set(Some(three));
        w.run_clicks.borrow_mut().push(APPLY_FIX);
        b.sync(&mut tree);
        assert!(b.take_fixes().is_empty(), "a menu first");
        let (menu, chosen, _) = b.fix_menu.as_ref().cloned().unwrap();
        assert!(tree.is_overlay(menu));
        chosen.set(Some(1));
        b.sync(&mut tree);
        assert_eq!(b.take_fixes()[0].title, "use b");
        assert!(!tree.is_overlay(menu));
    }
}
