//! The Run tool window (⌘4, D-142, D-176): run configurations' output, a
//! tab per configuration (a ▶ before its name), as IntelliJ's. Each run is
//! a console on pipes (`Session::spawn_piped`): the command line first,
//! italic and grey, then the program's output, its standard error in red;
//! `file:line` links work, and typed lines go to its input. A tab spins
//! while its process runs; when it ends, "Process finished with exit code
//! N" is printed and the tab stays. Running a configuration again reuses
//! its tab (the old process, if still running, is stopped). The toolbar:
//! Rerun, Debug, Stop, Find (a field in the toolbar's row: Enter or ⌘G
//! for the match above, ⇧⌘G below, Escape closes), Scroll to the End and
//! Clear All.
//!
//! What can be run comes from run configurations (ADR 0010, 0011), made by
//! languages' configuration types, a ▶'s from the language's runnables
//! (`language::run_markers`, ADR 0006): the gutter's ▶, Run ▸ Run Context
//! Configuration (⌃⇧R) at the caret, and Run ▸ Run (⌃R) for the last one.
//! Stop is ⌘F2; ⌘R in the Run window reruns.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use oxide_terminal::{Session, TerminalView};
use oxide_ui::Waker;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{IconBar, Panel, Popup, TabBar, TabItem, TextField};
use oxide_ui::kit::{
    AccessCx, Action, EventCx, OverlayOptions, Placement, Widget, WidgetId, WidgetTree, actions,
};

use crate::editors::TabRequest;
use crate::profile::RunConfig;
use crate::{Anchor, ToolWindow, WorkbenchHandle};

/// Run ▸ Run: the last configuration again (IntelliJ's `Run`, ⌃R).
pub const RUN: Action = Action::new("run.run");
/// Run ▸ Run Context Configuration: the ▶ at or above the caret (⌃⇧R).
pub const RUN_CONTEXT: Action = Action::new("run.runContext");
/// Run ▸ Stop (⌘F2).
pub const STOP: Action = Action::new("run.stop");
/// Run ▸ Run… (⌃⌥R) and Debug… (⌃⌥D): a configuration to run or debug,
/// from a popup (ADR 0010).
pub const CHOOSE_RUN: Action = Action::new("run.chooseRun");
pub const CHOOSE_DEBUG: Action = Action::new("run.chooseDebug");
/// Run ▸ Edit Configurations… (ADR 0010).
pub const EDIT_CONFIGS: Action = Action::new("run.editConfigurations");

struct RunTab {
    view: WidgetId,
    config: RunConfig,
    /// The "Process finished" line has been printed.
    reported: bool,
}

/// What `sync` asks of the workbench.
#[derive(Default)]
pub struct Outcome {
    /// Show the Run tool window (a run started).
    pub show: bool,
    pub notice: Option<String>,
    /// Debug this configuration (the toolbar's Debug).
    pub debug: Option<String>,
    /// Open Edit Configurations at this configuration (the toolbar's gear).
    pub edit: Option<String>,
}

/// The toolbar's buttons, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Rerun,
    Debug,
    Stop,
    Find,
    ScrollToEnd,
    Clear,
    /// Edit Configurations at the run's configuration.
    Edit,
}

/// In IntelliJ's groups: the run's, the output's, the configuration's.
const TOOLS: [Tool; 7] = [
    Tool::Rerun,
    Tool::Debug,
    Tool::Stop,
    Tool::Find,
    Tool::ScrollToEnd,
    Tool::Clear,
    Tool::Edit,
];
const TOOL_GROUPS: [usize; 3] = [3, 3, 1];

/// What the find field asks.
enum FindRequest {
    Text(String),
    /// The next match above (`true`) or below.
    Next(bool),
    Close,
}

/// The find field's box: its keys (Enter, ⌘G, ⇧⌘G, Escape) as requests.
struct FindKeys {
    requests: Rc<RefCell<Vec<FindRequest>>>,
}

impl Widget for FindKeys {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut oxide_ui::kit::DrawCx) {}

    fn perform(&mut self, _cx: &mut EventCx, action: &Action) -> bool {
        let r = if *action == actions::INSERT_NEWLINE || *action == actions::FIND_NEXT {
            FindRequest::Next(true)
        } else if *action == actions::FIND_PREVIOUS {
            FindRequest::Next(false)
        } else if *action == actions::CANCEL {
            FindRequest::Close
        } else {
            return false;
        };
        self.requests.borrow_mut().push(r);
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::INSERT_NEWLINE,
            actions::FIND_NEXT,
            actions::FIND_PREVIOUS,
            actions::CANCEL,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Search);
        cx.node.set_label("Find in output");
    }

    oxide_ui::impl_as_any!();
}

#[derive(Default)]
pub struct Run {
    /// The tab bar and the deck of outputs, once built.
    ids: Rc<Cell<Option<(WidgetId, WidgetId)>>>,
    /// The toolbar, its clicks, and which buttons were last enabled.
    toolbar: Rc<Cell<Option<WidgetId>>>,
    tools: Rc<RefCell<Vec<usize>>>,
    shown_tools: Vec<bool>,
    /// The find field (its overlay and field), its requests and its text.
    find_open: Option<(WidgetId, WidgetId)>,
    find_requests: Rc<RefCell<Vec<FindRequest>>>,
    find_text: String,
    requests: Rc<RefCell<Vec<TabRequest>>>,
    handle: Rc<RefCell<Option<WorkbenchHandle>>>,
    tabs: Vec<RunTab>,
    selected: Option<usize>,
    /// Asked to start, waiting for the next `sync` (it needs the waker).
    pending: Vec<RunConfig>,
    /// The last configuration run (⌃R).
    pub last: Option<RunConfig>,
    shown_running: Vec<bool>,
}

impl Run {
    /// The Run tool window (bottom, ⌘4).
    pub fn tool_window(&self) -> ToolWindow {
        let (ids, requests, handle) =
            (self.ids.clone(), self.requests.clone(), self.handle.clone());
        let (toolbar, tools) = (self.toolbar.clone(), self.tools.clone());
        let bar_cell: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let bar_for_content = bar_cell.clone();
        ToolWindow {
            id: "run".into(),
            title: "Run".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_run().clone()),
            stripe_label: "▶".into(),
            keys: Some("cmd+4".into()),
            open: false,
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let (sel, close) = (requests.clone(), requests.clone());
                let bar = tree.add(
                    TabBar::new()
                        .inline()
                        .small()
                        .on_select(move |_, i| sel.borrow_mut().push(TabRequest::Select(i)))
                        .on_close(move |_, i| close.borrow_mut().push(TabRequest::Close(i))),
                );
                bar_cell.set(Some(bar));
                bar
            })),
            content: Box::new(move |tree: &mut WidgetTree, wb| {
                *handle.borrow_mut() = Some(wb.clone());
                // The toolbar above the output (IntelliJ's console's).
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
                // Hairlines under the title and under the toolbar.
                let hairline = |tree: &mut WidgetTree| {
                    tree.add_child(
                        column,
                        Panel::new(Style {
                            flex_shrink: 0.0,
                            size: oxide_ui::kit::taffy::Size {
                                width: Dimension::percent(1.0),
                                height: Dimension::length(1.0),
                            },
                            ..Default::default()
                        })
                        .background(oxide_ui::theme::SHELL),
                    );
                };
                hairline(tree);
                let bar_row = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                            right: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                            top: oxide_ui::kit::taffy::LengthPercentage::length(2.0),
                            bottom: oxide_ui::kit::taffy::LengthPercentage::length(2.0),
                        },
                        ..Default::default()
                    }),
                );
                let t = tools.clone();
                let bar = tree.add_child(
                    bar_row,
                    IconBar::new(vec![
                        (oxide_ui::icons::run_rerun().clone(), "Rerun  ⌘R".into()),
                        (oxide_ui::icons::run_debug().clone(), "Debug".into()),
                        (oxide_ui::icons::run_stop().clone(), "Stop  ⌘F2".into()),
                        (oxide_ui::icons::general_search().clone(), "Find  ⌘F".into()),
                        (
                            oxide_ui::icons::general_scroll_down().clone(),
                            "Scroll to the End".into(),
                        ),
                        (
                            oxide_ui::icons::general_delete().clone(),
                            "Clear All".into(),
                        ),
                        (
                            oxide_ui::icons::general_settings().clone(),
                            "Edit Configuration…".into(),
                        ),
                    ])
                    .groups(&TOOL_GROUPS)
                    .on_click(move |_, i| t.borrow_mut().push(i)),
                );
                toolbar.set(Some(bar));
                hairline(tree);
                // The output, inset from the island's edges (IntelliJ's
                // console margin).
                let pad = |v: f32| oxide_ui::kit::taffy::LengthPercentage::length(v);
                let deck = tree.add_child(
                    column,
                    Panel::new(Style {
                        flex_direction: FlexDirection::Column,
                        flex_grow: 1.0,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: pad(6.0),
                            right: pad(4.0),
                            top: pad(6.0),
                            bottom: pad(2.0),
                        },
                        min_size: oxide_ui::kit::taffy::Size {
                            width: LengthPercentageAuto::length(0.0),
                            height: LengthPercentageAuto::length(0.0),
                        },
                        size: oxide_ui::kit::taffy::Size {
                            width: Dimension::percent(1.0),
                            height: Dimension::auto(),
                        },
                        ..Default::default()
                    }),
                );
                if let Some(bar) = bar_for_content.get() {
                    ids.set(Some((bar, deck)));
                }
                column
            }),
        }
    }

    /// Run `config` on the next `sync`.
    pub fn start(&mut self, config: RunConfig) {
        self.last = Some(config.clone());
        self.pending.push(config);
    }

    /// ⌘R in the Run window: the shown tab's configuration again.
    pub fn rerun_current(&mut self) {
        if let Some(c) = self
            .selected
            .and_then(|i| self.tabs.get(i))
            .map(|t| t.config.clone())
        {
            self.start(c);
        }
    }

    /// ⌘F2: interrupt the shown tab's process (⌃C), else any running one.
    pub fn stop(&self, tree: &mut WidgetTree) -> bool {
        let order = self.selected.into_iter().chain(0..self.tabs.len());
        for i in order {
            if let Some(v) = self
                .tabs
                .get(i)
                .and_then(|t| tree.get_mut_quiet::<TerminalView>(t.view))
                && !v.session.exited
            {
                v.session.interrupt();
                return true;
            }
        }
        false
    }

    /// End every run (the IDE is quitting).
    pub fn terminate_all(&self, tree: &mut WidgetTree) {
        for t in &self.tabs {
            if let Some(v) = tree.get_mut_quiet::<TerminalView>(t.view) {
                v.session.terminate();
            }
        }
    }

    /// Is this configuration's run going (the title bar's Rerun)?
    pub fn is_running(&self, tree: &mut WidgetTree, name: &str) -> bool {
        self.tabs.iter().any(|t| {
            t.config.name == name
                && tree
                    .get_mut_quiet::<TerminalView>(t.view)
                    .is_some_and(|v| !v.session.exited)
        })
    }

    /// Is anything running (Stop is enabled)?
    pub fn running(&self) -> bool {
        self.shown_running.iter().any(|r| *r)
    }

    /// Is `id` in a run's output (the focus is in the Run window)?
    pub fn contains(&self, tree: &WidgetTree, id: WidgetId) -> bool {
        self.ids
            .get()
            .is_some_and(|(_, deck)| tree.is_descendant_or_self(id, deck))
    }

    /// Each frame and wake: start what was asked for, handle tab clicks,
    /// take output, and report processes that ended.
    pub fn sync(&mut self, tree: &mut WidgetTree, waker: Option<&Waker>) -> Outcome {
        let mut out = Outcome::default();
        let Some((bar, deck)) = self.ids.get() else {
            return out;
        };
        if let Some(w) = waker {
            for config in std::mem::take(&mut self.pending) {
                let w = w.clone();
                // The command line first, italic and grey, as IntelliJ
                // shows it.
                let banner = format!(
                    "\x1b[3;90m{} {}\x1b[0m\r\n",
                    config.program,
                    config.args.join(" ")
                );
                let session = match Session::spawn_piped(
                    &config.cwd,
                    &config.program,
                    &config.args,
                    &config.env,
                    &config.name,
                    Some(&banner),
                    Arc::new(move || w.wake()),
                ) {
                    Ok(s) => s,
                    Err(e) => {
                        out.notice = Some(format!("Can't run {}: {e}", config.program));
                        continue;
                    }
                };
                let h = self.handle.borrow().clone();
                // The editor's line spacing (IntelliJ's console's).
                let view =
                    TerminalView::new(session)
                        .row_height(20.0)
                        .on_open_file(move |path, at| {
                            if let Some(h) = &h {
                                match at {
                                    Some((l, c)) => {
                                        h.open_at(path, (l.saturating_sub(1), c.saturating_sub(1)))
                                    }
                                    None => h.open(path),
                                }
                            }
                        });
                let view = tree.add_child(deck, view);
                // Running again reuses the configuration's tab (dropping
                // the old session stops its process).
                let i = match self.tabs.iter().position(|t| t.config.name == config.name) {
                    Some(i) => {
                        tree.remove(self.tabs[i].view);
                        self.tabs[i] = RunTab {
                            view,
                            config,
                            reported: false,
                        };
                        i
                    }
                    None => {
                        self.tabs.push(RunTab {
                            view,
                            config,
                            reported: false,
                        });
                        self.tabs.len() - 1
                    }
                };
                self.select(tree, bar, i);
                self.refresh(tree, bar);
                out.show = true;
            }
        }
        let requests: Vec<TabRequest> = self.requests.borrow_mut().drain(..).collect();
        for r in requests {
            match r {
                TabRequest::Select(i) => self.select(tree, bar, i),
                TabRequest::Close(i) if i < self.tabs.len() => {
                    let t = self.tabs.remove(i);
                    tree.remove(t.view);
                    let next = match self.selected {
                        Some(s) if s > i => Some(s - 1),
                        Some(s) if s == i => {
                            (!self.tabs.is_empty()).then(|| i.min(self.tabs.len() - 1))
                        }
                        s => s,
                    };
                    self.selected = None;
                    if let Some(n) = next {
                        self.select(tree, bar, n);
                    }
                    self.refresh(tree, bar);
                }
                TabRequest::Close(_) => {}
            }
        }
        // Output, and processes that ended.
        for t in &mut self.tabs {
            let Some(v) = tree.get_mut_quiet::<TerminalView>(t.view) else {
                continue;
            };
            let mut rects = v.poll();
            if v.session.exited && !t.reported {
                t.reported = true;
                let line = match v.session.exit_code {
                    Some(code) => format!("Process finished with exit code {code}"),
                    None => "Process finished (stopped)".to_string(),
                };
                v.session.print(&format!("\r\n\x1b[90m{line}\x1b[0m\r\n"));
                rects.push(tree.frame(t.view));
            }
            for r in rects {
                tree.invalidate(r);
            }
        }
        if self.running_now(tree) != self.shown_running {
            self.refresh(tree, bar);
        }
        self.run_toolbar(tree, &mut out);
        out
    }

    /// The shown tab's output view.
    fn current_view(&self) -> Option<WidgetId> {
        self.selected.and_then(|i| self.tabs.get(i)).map(|t| t.view)
    }

    /// The toolbar's clicks and enabled buttons, and the find field.
    fn run_toolbar(&mut self, tree: &mut WidgetTree, out: &mut Outcome) {
        let Some(bar) = self.toolbar.get() else {
            return;
        };
        let view = self.current_view();
        let clicks: Vec<usize> = self.tools.borrow_mut().drain(..).collect();
        for i in clicks {
            let Some(v) = view else { continue };
            match TOOLS.get(i) {
                Some(Tool::Rerun) => self.rerun_current(),
                Some(Tool::Edit) => {
                    out.edit = self
                        .selected
                        .and_then(|i| self.tabs.get(i))
                        .map(|t| t.config.name.clone());
                }
                Some(Tool::Debug) => {
                    out.debug = self
                        .selected
                        .and_then(|i| self.tabs.get(i))
                        .map(|t| t.config.name.clone());
                }
                Some(Tool::Stop) => {
                    self.stop(tree);
                }
                Some(Tool::Find) => self.open_find(tree, bar),
                Some(Tool::ScrollToEnd) | Some(Tool::Clear) => {
                    if let Some(t) = tree.get_mut_quiet::<TerminalView>(v) {
                        if TOOLS[i] == Tool::Clear {
                            t.session.clear();
                        } else {
                            t.session.scroll_to_end();
                        }
                    }
                    let f = tree.frame(v);
                    tree.invalidate(f);
                }
                None => {}
            }
        }
        // The find field: searches as it's typed, Enter and ⌘G for the
        // next match.
        if let Some((overlay, field)) = self.find_open {
            if !tree.is_overlay(overlay) {
                self.find_open = None;
            } else {
                let text = tree
                    .get_mut_quiet::<TextField>(field)
                    .map(|f| f.text().to_string())
                    .unwrap_or_default();
                if text != self.find_text {
                    self.find_requests
                        .borrow_mut()
                        .push(FindRequest::Text(text));
                }
            }
        }
        let requests: Vec<FindRequest> = self.find_requests.borrow_mut().drain(..).collect();
        for r in requests {
            let Some(v) = view else { continue };
            match r {
                FindRequest::Text(t) => {
                    self.find_text = t;
                    if let Some(tv) = tree.get_mut_quiet::<TerminalView>(v) {
                        tv.session.find("", true);
                        tv.session.find(&self.find_text, true);
                    }
                }
                FindRequest::Next(older) => {
                    if let Some(tv) = tree.get_mut_quiet::<TerminalView>(v) {
                        tv.session.find(&self.find_text, older);
                    }
                }
                FindRequest::Close => {
                    if let Some((overlay, _)) = self.find_open.take() {
                        tree.close_overlay(overlay);
                    }
                    tree.set_focus(Some(v));
                }
            }
            let f = tree.frame(v);
            tree.invalidate(f);
        }
        // Which buttons apply: all with a run shown, Stop while it runs.
        let running = view
            .and_then(|v| tree.get_mut_quiet::<TerminalView>(v))
            .is_some_and(|t| !t.session.exited);
        let enabled: Vec<bool> = TOOLS
            .iter()
            .map(|t| view.is_some() && (*t != Tool::Stop || running))
            .collect();
        if enabled != self.shown_tools {
            self.shown_tools = enabled.clone();
            if let Some(b) = tree.get_mut_quiet::<IconBar>(bar) {
                let rects: Vec<_> = enabled
                    .iter()
                    .enumerate()
                    .filter_map(|(i, on)| b.set_enabled(i, *on))
                    .collect();
                for r in rects {
                    tree.invalidate(r);
                }
            }
        }
    }

    /// Open the find field below the toolbar's Find button (or focus it).
    fn open_find(&mut self, tree: &mut WidgetTree, bar: WidgetId) {
        if let Some((overlay, field)) = self.find_open
            && tree.is_overlay(overlay)
        {
            tree.set_focus(Some(field));
            return;
        }
        // In the toolbar's row, after its buttons, clear of the output.
        let b = tree.frame(bar);
        let anchor = oxide_render::Rect::new(b.x + b.w + 12.0, b.y, 1.0, b.h);
        let overlay = tree.show_overlay(
            Popup { padding: 0.0 },
            anchor,
            OverlayOptions {
                placement: Placement::At,
                gap: 0.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
            },
        );
        let keys = tree.add_child(
            overlay,
            FindKeys {
                requests: self.find_requests.clone(),
            },
        );
        let mut field = TextField::new("Find in output  (Enter: next, Esc: close)").width(300.0);
        field.set_text(self.find_text.clone());
        let field = tree.add_child(keys, field);
        tree.set_focus(Some(field));
        self.find_open = Some((overlay, field));
    }

    fn running_now(&self, tree: &mut WidgetTree) -> Vec<bool> {
        self.tabs
            .iter()
            .map(|t| {
                tree.get_mut_quiet::<TerminalView>(t.view)
                    .is_some_and(|v| !v.session.exited)
            })
            .collect()
    }

    fn select(&mut self, tree: &mut WidgetTree, bar: WidgetId, i: usize) {
        if i >= self.tabs.len() {
            return;
        }
        for (j, t) in self.tabs.iter().enumerate() {
            tree.set_hidden(t.view, j != i);
        }
        self.selected = Some(i);
        if let Some(b) = tree.get_mut_quiet::<TabBar>(bar) {
            for r in b.set_selected(Some(i)) {
                tree.invalidate(r);
            }
        }
    }

    fn refresh(&mut self, tree: &mut WidgetTree, bar: WidgetId) {
        let running = self.running_now(tree);
        let items: Vec<TabItem> = self
            .tabs
            .iter()
            .zip(&running)
            .map(|(t, r)| TabItem {
                icon: Some(oxide_ui::icons::run_run().clone()),
                title: t.config.name.clone(),
                working: *r,
                ..Default::default()
            })
            .collect();
        self.shown_running = running;
        if let Some(b) = tree.get_mut::<TabBar>(bar) {
            b.set_tabs(items, self.selected);
        }
        tree.set_needs_layout();
    }
}
