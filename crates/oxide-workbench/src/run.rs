//! The Run tool window (⌘4, D-142, D-176, D-181): run configurations'
//! output, a tab per configuration (a ▶ before its name), as IntelliJ's.
//! Each run is a program on pipes shown in a console (`console.rs`): a
//! read-only editor, so it scrolls as the editor does. The command line
//! first, italic and grey, then the program's output, its standard error
//! in red; `file:line` links open with a click, and typed lines go to its
//! input. The view follows the output while it's at the end. A tab spins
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

use oxide_editor::EditorView;
use oxide_terminal::LinkTarget;
use winit::keyboard::{Key, ModifiersState};

use crate::console::{Chunk, ConsoleDoc, ConsoleStyles, Kind, Program};
use crate::test_runner::{
    Status, TestEvent, TestFormat, TestOutput, TestTree, TestTreeView, TreeAsk,
};
use oxide_ui::Waker;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{
    IconBar, Label, Panel, Popup, TabBar, TabItem, TextField, scroll_view,
};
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
    /// The console's box (it takes typing) and its read-only editor (a
    /// terminal run's: its terminal, D-638).
    view: WidgetId,
    editor: WidgetId,
    config: RunConfig,
    /// The program on pipes, or (`None`) on a pseudo-terminal, whose
    /// session the terminal widget (`editor`) holds (D-638).
    program: Option<Program>,
    /// It has ended, and how (D-637: a launch waits for it).
    exited: bool,
    /// Stop was pressed (S19): pressed again, it's killed.
    stop_asked: std::cell::Cell<bool>,
    doc: Rc<RefCell<ConsoleDoc>>,
    styles: Rc<ConsoleStyles>,
    input: Rc<RefCell<Vec<Typed>>>,
    /// The current find match (chars), to go on from.
    found: Option<std::ops::Range<usize>>,
    /// How its test output reads (a test run), and the test run.
    format: Option<TestFormat>,
    tests: Option<TestRun>,
    /// An external tool's run (D-818): its filters and when output shows
    /// the window, kept for Rerun.
    tool: Option<ToolRun>,
    /// A run from Test History (S22): its results as they ended, nothing
    /// to run again.
    history: bool,
}

/// How an external tool's run shows (D-818): its output filters, and
/// whether output on standard output or error opens the Run window
/// ("Make console active on message in stdout/stderr").
#[derive(Clone, Debug, Default)]
pub struct ToolRun {
    pub filters: Vec<crate::external_tools::OutputFilter>,
    pub on_out: bool,
    pub on_err: bool,
    /// A tool whose command had a `$Password$` (D-840): the tool and where
    /// it ran from, its password left out, so Rerun asks for it again
    /// rather than keeping it.
    pub again: Option<Box<(crate::external_tools::Tool, crate::external_tools::Context)>>,
}

/// Who a run is (D-841): a run configuration, or an external tool, by
/// name. They're kept apart, so a tool named as a configuration gets a
/// tab and an exit of its own and never replaces or stops the
/// configuration's.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum RunKey {
    Config(String),
    Tool(String),
}

impl RunKey {
    fn of(config: &RunConfig, tool: &Option<ToolRun>) -> Self {
        match tool {
            Some(_) => Self::Tool(config.name.clone()),
            None => Self::Config(config.name.clone()),
        }
    }
}

/// What's shown of a password in a command line (D-840).
pub const MASK: &str = "******";

/// `config` with `secret` masked in its program and arguments (D-840).
pub fn masked(config: &RunConfig, secret: &str) -> RunConfig {
    if secret.is_empty() {
        return config.clone();
    }
    RunConfig {
        program: config.program.replace(secret, MASK),
        args: config
            .args
            .iter()
            .map(|a| a.replace(secret, MASK))
            .collect(),
        ..config.clone()
    }
}

/// A tab's test run (D-185): the tree, its reader, and the widgets
/// showing them.
struct TestRun {
    tree: Rc<RefCell<TestTree>>,
    reader: Box<dyn TestOutput>,
    /// Standard output not yet a whole line.
    partial: String,
    view: WidgetId,
    toggles: WidgetId,
    status: WidgetId,
    progress: WidgetId,
    asks: Rc<RefCell<Vec<TreeAsk>>>,
    toggle_clicks: Rc<RefCell<Vec<usize>>>,
    /// The node the output shows (the root: everything), its own console
    /// (another read-only editor) and document.
    shown: usize,
    node_editor: WidgetId,
    node_doc: Rc<RefCell<ConsoleDoc>>,
    /// What the widgets last showed.
    seen: (u64, bool, bool, usize),
    /// The options last applied, and the run's end seen (S19).
    prefs_seen: Option<crate::test_runner::Prefs>,
    finish_seen: bool,
}

/// The progress strip under the status: done of total, red once a test
/// fails.
struct Progress {
    done: f32,
    failed: bool,
}

impl Widget for Progress {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(2.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, cx: &mut oxide_ui::kit::DrawCx) {
        let b = cx.bounds();
        let color = if self.failed {
            oxide_ui::theme::ERROR
        } else {
            oxide_ui::theme::PROGRESS_OK
        };
        let w = (b.w * self.done.clamp(0.0, 1.0)).round();
        cx.scene.quad(oxide_render::Quad::fill(
            oxide_render::Rect::new(b.x, b.y, w, b.h),
            color.get(),
        ));
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::ProgressIndicator);
        cx.node.set_numeric_value(self.done as f64);
    }

    oxide_ui::impl_as_any!();
}

/// A failed test's line (D-622), for the editor's mark.
#[derive(Clone, Debug, PartialEq)]
pub struct FailedLine {
    pub path: std::path::PathBuf,
    /// 0-based.
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub test: String,
    /// Where its Debug quick fix stops (D-631): the first place of the
    /// failure in the project, 0-based line.
    pub top: Option<(std::path::PathBuf, usize)>,
}

/// Tests' latest results by name (the gutter's marks).
pub type Results = Rc<std::collections::HashMap<String, Status>>;

/// What a test's menu (a right-click in the tree) does.
#[derive(Clone, Debug, PartialEq)]
pub enum TestMenu {
    Run(usize, Vec<String>, String),
    Debug(usize, Vec<String>, String),
    /// Go to Source: a test's name, and its place if its reader knows it.
    GoTo(String, Option<(std::path::PathBuf, usize)>),
    /// View Difference (D-623): the test's name and its two sides.
    Diff(Diff),
}

/// A failed equality's sides to compare (D-623): the test, expected,
/// actual.
pub type Diff = (String, String, String);

/// Run or debug some of a configuration's tests (D-185).
#[derive(Clone, Debug, PartialEq)]
pub struct RunTests {
    /// The configuration they're from.
    pub config: String,
    pub tests: Vec<String>,
    /// What to call a new configuration for them (a test's, a module's).
    pub label: String,
    pub debug: bool,
    /// In the same tab (Rerun Failed Tests), not as a new configuration.
    pub same_tab: bool,
}

/// What was typed into a console.
#[derive(Clone, Debug, PartialEq)]
enum Typed {
    Text(String),
    Enter,
    Backspace,
    Interrupt,
    EndOfInput,
}

/// A console's box: what its read-only editor declines (typing, Return,
/// Backspace, ⌃C, ⌃D) goes to the program.
struct ConsoleKeys {
    typed: Rc<RefCell<Vec<Typed>>>,
}

impl Widget for ConsoleKeys {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            flex_grow: 1.0,
            min_size: oxide_ui::kit::taffy::Size {
                width: LengthPercentageAuto::length(0.0),
                height: LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }
    }

    fn draw(&mut self, _cx: &mut oxide_ui::kit::DrawCx) {}

    fn event(&mut self, cx: &mut EventCx, event: &oxide_ui::kit::Event) -> bool {
        let t = match event {
            oxide_ui::kit::Event::Ime(winit::event::Ime::Commit(text)) => Typed::Text(text.clone()),
            oxide_ui::kit::Event::KeyDown(k)
                if cx.modifiers().contains(ModifiersState::CONTROL) =>
            {
                match &k.logical_key {
                    Key::Character(c) if c.eq_ignore_ascii_case("c") => Typed::Interrupt,
                    Key::Character(c) if c.eq_ignore_ascii_case("d") => Typed::EndOfInput,
                    _ => return false,
                }
            }
            _ => return false,
        };
        self.typed.borrow_mut().push(t);
        true
    }

    fn perform(&mut self, _cx: &mut EventCx, action: &Action) -> bool {
        let t = if *action == actions::INSERT_NEWLINE {
            Typed::Enter
        } else if *action == actions::DELETE_BACKWARD {
            Typed::Backspace
        } else if *action == actions::INSERT_TAB {
            Typed::Text("\t".into())
        } else {
            return false;
        };
        self.typed.borrow_mut().push(t);
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::INSERT_NEWLINE,
            actions::DELETE_BACKWARD,
            actions::INSERT_TAB,
        ]
        .contains(action)
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Log);
        cx.node.set_label("Run output");
    }

    oxide_ui::impl_as_any!();
}

/// How a run starts (D-637), as its configuration's options say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StartOptions {
    /// Open the Run window ("Open run/debug tool window when started").
    pub activate: bool,
    /// Focus it ("Focus run/debug tool window when started").
    pub focus: bool,
    /// Another tab while one of the same name runs ("Allow multiple
    /// instances"), instead of stopping it.
    pub parallel: bool,
}

impl Default for StartOptions {
    fn default() -> Self {
        Self {
            activate: true,
            focus: false,
            parallel: false,
        }
    }
}

/// A run asked for, started on the next `sync` (it needs the waker).
struct PendingRun {
    /// What's shown and kept (a password masked, D-840).
    config: RunConfig,
    /// The command as it runs, when it differs from `config` (it has a
    /// password): only spawned, then dropped.
    real: Option<Box<RunConfig>>,
    tests: Option<TestFormat>,
    options: StartOptions,
    tool: Option<ToolRun>,
}

impl PendingRun {
    fn key(&self) -> RunKey {
        RunKey::of(&self.config, &self.tool)
    }
}

impl RunTab {
    fn key(&self) -> RunKey {
        RunKey::of(&self.config, &self.tool)
    }

    /// The run configuration `name`'s tab (not a tool's).
    fn is_config(&self, name: &str) -> bool {
        self.tool.is_none() && self.config.name == name
    }
}

/// What `sync` asks of the workbench.
#[derive(Default)]
pub struct Outcome {
    /// Show the Run tool window (a run started).
    pub show: bool,
    /// And focus it (D-637).
    pub focus: bool,
    pub notice: Option<String>,
    /// Debug this configuration (the toolbar's Debug).
    pub debug: Option<String>,
    /// Open Edit Configurations at this configuration (the toolbar's gear).
    pub edit: Option<String>,
    /// Run or debug some tests (Rerun Failed, a test's menu), and go to a
    /// test's (or module's) source (D-185).
    pub run_tests: Option<RunTests>,
    pub goto_test: Option<String>,
    /// A place to show (a test's, from its reader): a file and its 0-based
    /// line.
    pub goto_place: Option<(std::path::PathBuf, usize)>,
    /// View Difference (D-623).
    pub diff: Option<Diff>,
    /// Set Auto-Test Delay chose this many seconds (D-634).
    pub autotest_delay: Option<u64>,
    /// Test Runner Settings' option `i` switched, or a sort chosen (S19).
    pub test_pref: Option<usize>,
    pub test_sort: Option<crate::test_runner::Sort>,
    /// Files a task's run edits (D-801), and files its links open.
    pub edits: Vec<(std::path::PathBuf, crate::console::TextEdit)>,
    pub open: Vec<std::path::PathBuf>,
}

/// The toolbar's buttons, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Rerun,
    /// Rerun Failed Tests (a test run with failures).
    RerunFailed,
    /// Rerun Automatically (D-625): a test run's toggle.
    AutoTest,
    Debug,
    Stop,
    Find,
    ScrollToEnd,
    Clear,
    /// Edit Configurations at the run's configuration.
    Edit,
}

/// In IntelliJ's groups: the run's, the output's, the configuration's.
const TOOLS: [Tool; 9] = [
    Tool::Rerun,
    Tool::RerunFailed,
    Tool::AutoTest,
    Tool::Debug,
    Tool::Stop,
    Tool::Find,
    Tool::ScrollToEnd,
    Tool::Clear,
    Tool::Edit,
];
const TOOL_GROUPS: [usize; 3] = [5, 3, 1];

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
    /// The tool window sits at the bottom: its terminals' rows sit on its
    /// bottom edge (D-1797855126), set by the workbench.
    pub at_bottom: bool,
    /// Highlights tasks' styled output (D-801), set by the workbench.
    pub styler: Option<crate::console::Styler>,
    /// The theme the styled output was highlighted in.
    styled_theme: u64,
    /// Works out styled output's highlighting on a worker (D-838), set by
    /// the workbench; without it, `styler` does on the UI thread.
    pub highlighter: Option<crate::console::Highlighter>,
    /// Highlighting being worked out: a job's number, its console and
    /// region; and where the workers' answers arrive.
    highlighting: Vec<(u64, std::rc::Weak<RefCell<ConsoleDoc>>, u64)>,
    highlight_jobs: u64,
    highlighted: Option<(
        std::sync::mpsc::Sender<Highlighted>,
        std::sync::mpsc::Receiver<Highlighted>,
    )>,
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
    /// Closing a tab whose program runs (S19's setting): `terminate`,
    /// `disconnect` or `ask`; tabs waiting for the answer (their views);
    /// answers given (a view and whether to terminate; `None`: keep the
    /// tab); and programs left running without their tabs.
    pub on_close_running: String,
    /// Local History's automatic labels (S19): a test run's outcome, for
    /// the workbench to put on the project.
    pub history_labels: Vec<String>,
    close_asks: Vec<WidgetId>,
    close_answers: Vec<(WidgetId, Option<bool>)>,
    disconnected: Vec<Program>,
    handle: Rc<RefCell<Option<WorkbenchHandle>>>,
    tabs: Vec<RunTab>,
    selected: Option<usize>,
    /// Asked to start, waiting for the next `sync` (it needs the waker),
    /// with how its test output reads.
    pending: Vec<PendingRun>,
    /// How each configuration's last run ended, by name (D-637: a launch
    /// waiting on it goes on only after exit code 0); none while it runs.
    exits: std::collections::HashMap<RunKey, Option<i32>>,
    /// Tools to run again whose password is asked first (D-840), taken by
    /// the workbench.
    pub tool_reruns: Vec<(crate::external_tools::Tool, crate::external_tools::Context)>,
    /// The test trees' toggles (all runs'), a test's menu, and a count of
    /// test results' changes (the gutter's marks follow it).
    hide_passed: bool,
    hide_ignored: bool,
    menu: crate::status::Choices<TestMenu>,
    pub results_version: u64,
    results_cache: RefCell<Option<(u64, Results)>>,
    /// The last configuration run (⌃R).
    pub last: Option<RunConfig>,
    shown_running: Vec<bool>,
    /// Rerun Automatically (D-625): the configurations it's on for, by
    /// name, and when they're due to run again (a change on disk, after
    /// the delay).
    auto_test: std::collections::HashSet<String>,
    auto_due: Option<std::time::Instant>,
    shown_auto: Option<bool>,
    /// How to start a run, over the window without runs (D-452; it said
    /// "Nothing to show", D-239), and its links clicked.
    empty: Rc<Cell<Option<WidgetId>>>,
    empty_links: Rc<RefCell<Vec<crate::debug::EmptyLink>>>,
    /// The project's folder: a failure's places are looked for in it
    /// (D-631).
    pub project: std::path::PathBuf,
    /// Rerun Automatically's delay in seconds (the workbench's setting),
    /// and Test Runner Settings' menu while it's open (D-634).
    pub autotest_delay: u64,
    settings_menu: Option<(WidgetId, Rc<Cell<Option<usize>>>)>,
    /// Test History's menu (S22) while it's open, and its runs.
    history_menu: Option<HistoryMenu>,
    /// The test runner's options (S19, the workbench's settings).
    pub test_prefs: crate::test_runner::Prefs,
}

/// Test History's open menu (S22): its overlay, the row chosen, the runs.
type HistoryMenu = (
    WidgetId,
    Rc<Cell<Option<usize>>>,
    Vec<crate::test_history::Entry>,
);

/// A highlighting job's number and its layers (D-838).
type Highlighted = (u64, Vec<oxide_syntax::Layer>);

/// Test Runner Settings' rows past the delays (S19): the sorts, then the
/// options.
const SORT_ROW: usize = 100;
const PREF_ROW: usize = 200;

/// Set Auto-Test Delay's choices: 1 to this many seconds (IntelliJ's
/// `AdjustAutotestDelayActionGroup.MAX_DELAY`).
const AUTOTEST_DELAYS: u64 = 10;

/// The Run window's empty state (D-452), as RustRover's.
const RUN_HINTS: crate::debug::StartHints = crate::debug::StartHints {
    verb: "run",
    menu_item: "Run",
    keys: "⌃⌥R",
    help: "Running code",
};

impl Run {
    /// The Run tool window (bottom, ⌘4).
    pub fn tool_window(&self) -> ToolWindow {
        let (ids, requests, handle) =
            (self.ids.clone(), self.requests.clone(), self.handle.clone());
        let (toolbar, tools) = (self.toolbar.clone(), self.tools.clone());
        let bar_cell: Rc<Cell<Option<WidgetId>>> = Rc::default();
        let bar_for_content = bar_cell.clone();
        let (empty_cell, empty_links) = (self.empty.clone(), self.empty_links.clone());
        ToolWindow {
            controls: crate::Controls::default(),
            id: "run".into(),
            title: "Run".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_run().clone()),
            stripe_label: "▶".into(),
            keys: Some("cmd+4".into()),
            open: false,
            title_widget: None,
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let (sel, close, moved) = (requests.clone(), requests.clone(), requests.clone());
                let bar = tree.add(
                    TabBar::new()
                        .inline()
                        .small()
                        .on_select(move |_, i| sel.borrow_mut().push(TabRequest::Select(i)))
                        .on_close(move |_, i| close.borrow_mut().push(TabRequest::Close(i)))
                        .on_reorder(move |_, a, b| {
                            moved.borrow_mut().push(TabRequest::Reorder(a, b))
                        }),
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
                        (
                            oxide_ui::icons::run_restart_failed().clone(),
                            "Rerun Failed Tests".into(),
                        ),
                        (
                            oxide_ui::icons::rerun_automatically().clone(),
                            "Rerun Automatically".into(),
                        ),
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
                // Without runs: how to start one (D-452), as RustRover's.
                let hints = crate::debug::empty_state(tree, &RUN_HINTS, &empty_links);
                empty_cell.set(Some(crate::empty_state(tree, column, hints)));
                column
            }),
        }
    }

    /// Run `config` on the next `sync`; `tests`: it runs tests, read so.
    pub fn start(&mut self, config: RunConfig, tests: Option<TestFormat>) {
        self.start_with(config, tests, StartOptions::default());
    }

    /// [`start`](Self::start), as `options` say (D-637).
    /// Whether a task is about to run (D-801): its files are saved first.
    pub fn task_pending(&self) -> bool {
        self.pending.iter().any(|p| p.config.task.is_some())
    }

    pub fn start_with(
        &mut self,
        config: RunConfig,
        tests: Option<TestFormat>,
        options: StartOptions,
    ) {
        self.last = Some(config.clone());
        self.exits.remove(&RunKey::Config(config.name.clone()));
        self.pending.push(PendingRun {
            config,
            real: None,
            tests,
            options,
            tool: None,
        });
    }

    /// The runs waiting to start, by name, with their options (tests).
    #[cfg(test)]
    pub fn pending_for_tests(&self) -> Vec<(String, StartOptions)> {
        self.pending
            .iter()
            .map(|p| (p.config.name.clone(), p.options))
            .collect()
    }

    /// The waiting runs' commands as shown, and as they'd run (tests).
    #[cfg(test)]
    pub fn pending_commands_for_tests(&self) -> Vec<(RunConfig, RunConfig)> {
        self.pending
            .iter()
            .map(|p| {
                let real = p.real.as_deref().unwrap_or(&p.config).clone();
                (p.config.clone(), real)
            })
            .collect()
    }

    /// A waiting run as if it had run and ended with `code` (tests): a
    /// configuration's, or a tool's that has that name if no
    /// configuration's is waiting.
    #[cfg(test)]
    pub fn finish_for_tests(&mut self, name: &str, code: i32) {
        let key = if !self.is_pending(name) && self.tool_pending(name) {
            RunKey::Tool(name.into())
        } else {
            RunKey::Config(name.into())
        };
        self.pending.retain(|p| p.key() != key);
        self.exits.insert(key, Some(code));
    }

    /// A tab as if `config` had run in it (tests).
    #[cfg(test)]
    pub fn push_tab_for_tests(
        &mut self,
        tree: &mut WidgetTree,
        config: RunConfig,
        tool: Option<ToolRun>,
    ) {
        let view = tree.add(Panel::new(Style::default()));
        self.selected = Some(self.tabs.len());
        self.tabs.push(RunTab {
            view,
            editor: view,
            config,
            program: None,
            exited: false,
            stop_asked: std::cell::Cell::new(false),
            doc: Rc::default(),
            styles: Rc::new(ConsoleStyles::new(Rc::default(), Default::default())),
            input: Rc::default(),
            found: None,
            format: None,
            tests: None,
            tool,
            history: false,
        });
    }

    /// The tool run waiting to start, taken (tests): what a tab would
    /// keep.
    #[cfg(test)]
    pub fn take_pending_tool_for_tests(&mut self) -> Option<(RunConfig, ToolRun)> {
        let i = self.pending.iter().position(|p| p.tool.is_some())?;
        let p = self.pending.remove(i);
        Some((p.config, p.tool?))
    }

    /// How the last run of configuration `name` ended (D-637): `None`
    /// while it hasn't (or never ran), else its exit code (`None` inside:
    /// stopped).
    pub fn exit_code(&self, name: &str) -> Option<Option<i32>> {
        self.exits.get(&RunKey::Config(name.into())).copied()
    }

    /// Forget how configuration `name`'s last run ended (S22: Run Tests
    /// awaits the next one's).
    pub fn forget_exit(&mut self, name: &str) {
        self.exits.remove(&RunKey::Config(name.into()));
    }

    /// Record that configuration `name`'s run ended with `code` (tests:
    /// runs don't start without the UI's waker).
    #[cfg(test)]
    pub fn set_exit_for_tests(&mut self, name: &str, code: Option<i32>) {
        self.pending.retain(|p| p.config.name != name);
        self.exits.insert(RunKey::Config(name.into()), code);
    }

    /// [`exit_code`](Self::exit_code) for the external tool `name`'s run
    /// (D-841).
    pub fn tool_exit_code(&self, name: &str) -> Option<Option<i32>> {
        self.exits.get(&RunKey::Tool(name.into())).copied()
    }

    /// Whether the external tool `name` is waiting to start (D-841).
    pub fn tool_pending(&self, name: &str) -> bool {
        self.pending
            .iter()
            .any(|p| p.key() == RunKey::Tool(name.into()))
    }

    /// What the latest run of `name` printed (an agent's
    /// `execute_run_configuration`, D-692): its console's text, or its
    /// terminal's for a run on a pseudo-terminal. `None` if it has no tab.
    pub fn output_of(&self, tree: &mut WidgetTree, name: &str) -> Option<String> {
        let tab = self.tabs.iter().rev().find(|t| t.is_config(name))?;
        if tab.program.is_some() || tab.tests.is_some() {
            return Some(tab.doc.borrow().lines.join("\n"));
        }
        match tree.get_mut_quiet::<oxide_terminal::TerminalView>(tab.editor) {
            Some(t) => Some(t.session.text()),
            None => Some(tab.doc.borrow().lines.join("\n")),
        }
    }

    /// Whether `name` is waiting to start (D-692).
    pub fn is_pending(&self, name: &str) -> bool {
        self.pending
            .iter()
            .any(|p| p.key() == RunKey::Config(name.into()))
    }

    /// The Run tool window's toggle (`toolwindow.run`).
    pub fn action() -> Action {
        Action(format!("toolwindow.{}", "run").into())
    }

    /// The empty state's links clicked since the last call (D-452).
    pub fn take_empty_links(&self) -> Vec<crate::debug::EmptyLink> {
        std::mem::take(&mut *self.empty_links.borrow_mut())
    }

    /// The empty state while there are no runs (D-239, D-452).
    pub fn sync_empty(&self, tree: &mut WidgetTree) {
        if let Some(e) = self.empty.get() {
            let none = !self.has_tabs();
            if tree.is_hidden(e) == none {
                tree.set_hidden(e, !none);
            }
        }
    }

    /// The empty state, once built.
    #[cfg(test)]
    pub fn empty_state(&self) -> Option<WidgetId> {
        self.empty.get()
    }

    /// Whether there are runs to show, finished or not, or one about to
    /// start.
    pub fn has_tabs(&self) -> bool {
        !self.tabs.is_empty() || !self.pending.is_empty()
    }

    /// Files changed on disk (D-625): test runs with Rerun Automatically
    /// on run again once `delay` has passed without another change (Git's
    /// own state doesn't count). The waker wakes the UI then.
    pub fn files_changed(
        &mut self,
        paths: &[std::path::PathBuf],
        delay: std::time::Duration,
        waker: Option<&Waker>,
    ) {
        if self.auto_test.is_empty()
            || !paths
                .iter()
                .any(|p| !p.components().any(|c| c.as_os_str() == ".git"))
        {
            return;
        }
        self.auto_due = Some(std::time::Instant::now() + delay);
        if let Some(w) = waker {
            let w = w.clone();
            let _ = std::thread::Builder::new()
                .name("auto-test".into())
                .spawn(move || {
                    std::thread::sleep(delay);
                    w.wake();
                });
        }
    }

    /// Rerun Automatically is on for configuration `name` (D-625).
    #[cfg(test)]
    pub fn auto_test(&self, name: &str) -> bool {
        self.auto_test.contains(name)
    }

    /// Turn Rerun Automatically on or off for configuration `name`.
    pub fn set_auto_test(&mut self, name: &str, on: bool) {
        if on {
            self.auto_test.insert(name.to_string());
        } else {
            self.auto_test.remove(name);
        }
    }

    /// The due automatic reruns (D-625): those whose run has ended start
    /// again; one still running waits for its end (the wake it sends).
    fn run_auto_tests(&mut self) {
        let Some(due) = self.auto_due else { return };
        if std::time::Instant::now() < due {
            return;
        }
        let mut waiting = false;
        let mut again = Vec::new();
        for t in &self.tabs {
            if t.tests.is_none() || t.tool.is_some() || !self.auto_test.contains(&t.config.name) {
                continue;
            }
            if t.exited {
                again.push((t.config.clone(), t.format));
            } else {
                waiting = true;
            }
        }
        if !waiting {
            self.auto_due = None;
        }
        for (c, f) in again {
            if !self
                .pending
                .iter()
                .any(|p| p.key() == RunKey::Config(c.name.clone()))
            {
                self.pending.push(PendingRun {
                    config: c,
                    real: None,
                    tests: f,
                    options: StartOptions::default(),
                    tool: None,
                });
            }
        }
    }

    /// The tab a new run of `key` goes in: its last one (dropping the old
    /// program stops it), or with multiple instances allowed (D-637) only
    /// one whose run has ended. A tool's and a configuration's of the same
    /// name are different runs (D-841).
    fn tab_for(&self, key: &RunKey, parallel: bool) -> Option<usize> {
        self.tabs
            .iter()
            .position(|t| t.key() == *key && (!parallel || t.exited))
    }

    /// ⌘R in the Run window: the shown tab's configuration again.
    pub fn rerun_current(&mut self) {
        if let Some((c, f, tool)) = self
            .selected
            .and_then(|i| self.tabs.get(i))
            .map(|t| (t.config.clone(), t.format, t.tool.clone()))
        {
            self.rerun(c, f, tool);
        }
    }

    /// Run a tab's run again: a configuration, or a tool, whose password
    /// (D-840) is asked again (by the workbench) rather than kept.
    fn rerun(&mut self, c: RunConfig, f: Option<TestFormat>, tool: Option<ToolRun>) {
        match tool {
            Some(ToolRun {
                again: Some(again), ..
            }) => self.tool_reruns.push(*again),
            Some(t) => self.start_tool(c, StartOptions::default(), t, None),
            None => self.start(c, f),
        }
    }

    /// Run an external tool (D-818) on the next `sync`: its output in a
    /// tab, with its filters' links. `secret`: its `$Password$`'s answer,
    /// masked in all that's shown and kept (D-840); only the process gets
    /// it.
    pub fn start_tool(
        &mut self,
        config: RunConfig,
        options: StartOptions,
        tool: ToolRun,
        secret: Option<&str>,
    ) {
        let (config, real) = match secret.filter(|s| !s.is_empty()) {
            Some(s) => (masked(&config, s), Some(Box::new(config))),
            None => (config, None),
        };
        self.last = Some(config.clone());
        self.exits.remove(&RunKey::Tool(config.name.clone()));
        self.pending.push(PendingRun {
            config,
            real,
            tests: None,
            options,
            tool: Some(tool),
        });
    }

    /// Every test's latest result, by name (the gutter's marks): later
    /// tabs' over earlier ones', and earlier runs' kept.
    pub fn test_results(&self) -> Results {
        if let Some((v, r)) = &*self.results_cache.borrow()
            && *v == self.results_version
        {
            return r.clone();
        }
        // Earlier results stay until a test runs again (a rerun's tab
        // replaces the tree it came from).
        let mut out: std::collections::HashMap<String, Status> = self
            .results_cache
            .borrow()
            .as_ref()
            .map(|(_, r)| (**r).clone())
            .unwrap_or_default();
        for t in self.tabs.iter().filter_map(|t| t.tests.as_ref()) {
            for (name, st) in t.tree.borrow().statuses() {
                if matches!(st, Status::Passed | Status::Failed) {
                    out.insert(name.to_string(), st);
                }
            }
        }
        let out = Rc::new(out);
        *self.results_cache.borrow_mut() = Some((self.results_version, out.clone()));
        out
    }

    /// Failed tests' lines (D-622), from each test's latest result: the
    /// file, 0-based line and column, and the failure's message. A test
    /// that passed later (in a later tab) has none.
    pub fn failed_lines(&self) -> Vec<FailedLine> {
        let mut by_name: std::collections::HashMap<String, Option<FailedLine>> =
            std::collections::HashMap::new();
        for t in self.tabs.iter().filter_map(|t| t.tests.as_ref()) {
            let tree = t.tree.borrow();
            for n in tree.nodes.iter().filter(|n| n.test) {
                match n.status {
                    Status::Passed => {
                        by_name.insert(n.full.clone(), None);
                    }
                    Status::Failed => {
                        let line = n.location.as_ref().map(|(p, l, c)| FailedLine {
                            path: p.clone(),
                            line: *l,
                            column: *c,
                            message: n
                                .failure
                                .as_ref()
                                .map_or(String::new(), |f| f.message.clone()),
                            test: n.full.clone(),
                            top: n.top.clone(),
                        });
                        by_name.insert(n.full.clone(), line);
                    }
                    _ => {}
                }
            }
        }
        let mut out: Vec<FailedLine> = by_name.into_values().flatten().collect();
        out.sort_by(|a, b| (&a.path, a.line, &a.test).cmp(&(&b.path, b.line, &b.test)));
        out
    }

    /// Tabs closed while their programs run, waiting to be asked about
    /// (S19): each one's view and its configuration's name.
    pub fn take_close_asks(&mut self) -> Vec<(WidgetId, String)> {
        std::mem::take(&mut self.close_asks)
            .into_iter()
            .filter_map(|v| {
                let t = self.tabs.iter().find(|t| t.view == v)?;
                Some((v, t.config.name.clone()))
            })
            .collect()
    }

    /// The answer for a tab asked about: terminate its program, leave it
    /// running (`Some(false)`), or keep the tab (`None`). Done on the next
    /// `sync`.
    pub fn answer_close(&mut self, view: WidgetId, terminate: Option<bool>) {
        self.close_answers.push((view, terminate));
    }

    /// ⌘F2: interrupt the shown tab's process (⌃C), else any running one;
    /// pressed again while it's still going, end it at once (S19,
    /// IntelliJ's Terminate).
    pub fn stop(&self, tree: &mut WidgetTree) -> bool {
        let order = self.selected.into_iter().chain(0..self.tabs.len());
        for i in order {
            if let Some(t) = self.tabs.get(i)
                && !t.exited
            {
                stop_tab(tree, t);
                return true;
            }
        }
        false
    }

    /// Stop this configuration's run (D-641: the run widget list's inline
    /// Stop), interrupting it as ⌘F2 does.
    pub fn stop_named(&self, tree: &mut WidgetTree, name: &str) -> bool {
        match self.tabs.iter().find(|t| t.is_config(name) && !t.exited) {
            Some(t) => {
                stop_tab(tree, t);
                true
            }
            None => false,
        }
    }

    /// End every run (the IDE is quitting).
    pub fn terminate_all(&self, tree: &mut WidgetTree) {
        for t in &self.tabs {
            match &t.program {
                Some(p) => p.terminate(),
                None => interrupt(tree, t),
            }
        }
    }

    /// Is this configuration's run going (the title bar's Rerun)?
    pub fn is_running(&self, _tree: &mut WidgetTree, name: &str) -> bool {
        self.tabs.iter().any(|t| t.is_config(name) && !t.exited)
    }

    /// Is this configuration about to run or running (D-615: a launch
    /// waits for it)?
    pub fn busy(&self, name: &str) -> bool {
        self.is_pending(name) || self.tabs.iter().any(|t| t.is_config(name) && !t.exited)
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
        self.run_auto_tests();
        if let Some(w) = waker {
            for PendingRun {
                config,
                real,
                tests: format,
                options,
                tool,
            } in std::mem::take(&mut self.pending)
            {
                let w = w.clone();
                let wake = Arc::new(move || w.wake());
                // On a pseudo-terminal, in a terminal (D-638), unless it
                // runs tests (their output is read, as RustRover's).
                let terminal = config.terminal && format.is_none() && config.task.is_none();
                let command_line = format!("{} {}", config.program, config.args.join(" "));
                let (program, term) = if terminal {
                    let spawned = real.as_deref().unwrap_or(&config);
                    match self.spawn_terminal(tree, deck, spawned, &command_line, wake) {
                        Ok(id) => (None, Some(id)),
                        Err(e) => {
                            out.notice = Some(format!("Can't run {}: {e}", config.program));
                            continue;
                        }
                    }
                } else if let Some(task) = &config.task {
                    // Work in the process (D-801): no command line.
                    match Program::task(task, wake) {
                        Ok(p) => (Some(p), None),
                        Err(e) => {
                            out.notice = Some(format!("Can't run {}: {e}", config.name));
                            continue;
                        }
                    }
                } else {
                    let program = match Program::spawn(real.as_deref().unwrap_or(&config), wake) {
                        Ok(p) => p,
                        Err(e) => {
                            out.notice = Some(format!("Can't run {}: {e}", config.program));
                            continue;
                        }
                    };
                    (Some(program), None)
                };
                // The command line first, italic and grey, as IntelliJ
                // shows it.
                let doc: Rc<RefCell<ConsoleDoc>> = Rc::default();
                if !terminal && config.task.is_none() {
                    doc.borrow_mut()
                        .write(&format!("{command_line}\n"), Kind::Command);
                }
                let mut styles = ConsoleStyles::new(doc.clone(), config.cwd.clone());
                if let Some(t) = &tool {
                    styles.filters = t.filters.clone();
                }
                let styles = Rc::new(styles);
                let input: Rc<RefCell<Vec<Typed>>> = Rc::default();
                let keys = ConsoleKeys {
                    typed: input.clone(),
                };
                // A test run: the tree beside the output (IntelliJ's).
                let (view, editor, tests) = match (term, format) {
                    (Some(id), _) => (id, id, None),
                    (None, Some(f)) => {
                        let (view, editor, run) = test_layout(tree, deck, keys, f, styles.clone());
                        (view, editor, Some(run))
                    }
                    (None, None) => {
                        let view = tree.add_child(deck, keys);
                        let editor = console_editor(tree, view, styles.clone());
                        (view, editor, None)
                    }
                };
                let tab = RunTab {
                    view,
                    editor,
                    config,
                    program,
                    exited: false,
                    stop_asked: std::cell::Cell::new(false),
                    doc,
                    styles,
                    input,
                    found: None,
                    format,
                    tests,
                    tool,
                    history: false,
                };
                // Running again reuses the configuration's tab (dropping
                // the old program stops it); with multiple instances
                // allowed (D-637), only a tab whose run has ended, else
                // it gets a tab of its own, as IntelliJ's.
                let i = match self.tab_for(&tab.key(), options.parallel) {
                    Some(i) => {
                        tree.remove(self.tabs[i].view);
                        self.tabs[i] = tab;
                        i
                    }
                    None => {
                        self.tabs.push(tab);
                        self.tabs.len() - 1
                    }
                };
                self.select(tree, bar, i);
                self.refresh(tree, bar);
                out.show |= options.activate;
                if options.focus {
                    out.focus = true;
                    let e = self.tabs[i].editor;
                    tree.set_focus(Some(e));
                }
            }
        }
        let mut requests: Vec<TabRequest> = self.requests.borrow_mut().drain(..).collect();
        // Answers to "close a running tab?" (S19): closed as chosen.
        let mut forced: Vec<(WidgetId, &'static str)> = Vec::new();
        for (view, terminate) in std::mem::take(&mut self.close_answers) {
            if let (Some(t), Some(i)) = (terminate, self.tabs.iter().position(|t| t.view == view)) {
                forced.push((view, if t { "terminate" } else { "disconnect" }));
                // Before any other close this frame, while `i` is right.
                requests.insert(0, TabRequest::Close(i));
            }
        }
        for r in requests {
            match r {
                TabRequest::Select(i) => self.select(tree, bar, i),
                TabRequest::Close(i) if i < self.tabs.len() => {
                    // Still running (S19): as the setting says.
                    let view = self.tabs[i].view;
                    let running = !self.tabs[i].exited;
                    let how = match forced.iter().find(|(v, _)| *v == view) {
                        Some((_, h)) => *h,
                        None if running => self.on_close_running.as_str(),
                        None => "terminate",
                    };
                    if how == "ask" {
                        let v = self.tabs[i].view;
                        if !self.close_asks.contains(&v) {
                            self.close_asks.push(v);
                        }
                        continue;
                    }
                    let mut t = self.tabs.remove(i);
                    if how == "disconnect"
                        && let Some(p) = t.program.take()
                    {
                        self.disconnected.push(p);
                    }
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
                TabRequest::Reorder(from, to) => {
                    self.selected =
                        crate::editors::move_tab(&mut self.tabs, self.selected, from, to);
                    self.refresh(tree, bar);
                }
                TabRequest::Close(_)
                | TabRequest::Menu(..)
                | TabRequest::CloseAll
                | TabRequest::CloseOthers(_)
                | TabRequest::Drag(_) => {}
            }
        }
        // Highlighting worked out on workers (D-838).
        if let Some((_, rx)) = &self.highlighted {
            for (job, layers) in rx.try_iter() {
                let Some(i) = self.highlighting.iter().position(|(j, _, _)| *j == job) else {
                    continue;
                };
                let (_, doc, region) = self.highlighting.remove(i);
                if let Some(doc) = doc.upgrade() {
                    doc.borrow_mut().apply_layers(region, layers);
                    if let Some(t) = self.tabs.iter().find(|t| Rc::ptr_eq(&t.doc, &doc)) {
                        show_changes(tree, t.editor, &t.doc);
                    }
                }
            }
        }
        // Highlighted output follows a theme change (D-801).
        let theme = oxide_ui::theme::generation();
        if theme != self.styled_theme {
            self.styled_theme = theme;
            if let Some(s) = &self.styler {
                for t in &self.tabs {
                    if t.doc.borrow().has_regions() {
                        t.doc.borrow_mut().restyle(s);
                    }
                }
            }
        }
        // Typing, output, processes that ended, link clicks, test trees.
        let handle = self.handle.borrow().clone();
        let mut menus = Vec::new();
        // Test Runner Settings clicked: its toolbar (D-634).
        let mut settings_at: Option<WidgetId> = None;
        let mut history_at: Option<WidgetId> = None;
        for t in self.tabs.iter_mut() {
            let typed: Vec<Typed> = t.input.borrow_mut().drain(..).collect();
            for k in typed {
                let mut doc = t.doc.borrow_mut();
                let Some(program) = t.program.as_mut() else {
                    continue;
                };
                match k {
                    Typed::Text(s) if !t.exited => doc.type_text(&s),
                    Typed::Backspace => {
                        doc.backspace();
                    }
                    Typed::Enter if !t.exited => {
                        let line = doc.take_input();
                        program.send_line(&line);
                    }
                    Typed::Interrupt => program.interrupt(),
                    Typed::EndOfInput => program.close_input(),
                    _ => {}
                }
            }
            // A terminal run (D-638): its output drawn, and its end.
            if t.program.is_none() {
                if let Some(v) = tree.get_mut_quiet::<oxide_terminal::TerminalView>(t.editor) {
                    let mut rects = v.set_bottom_aligned(self.at_bottom);
                    rects.extend(v.poll());
                    if v.session.exited && !t.exited {
                        t.exited = true;
                        let code = v.session.exit_code;
                        self.exits.insert(t.key(), code);
                        let line = match code {
                            Some(code) => format!("Process finished with exit code {code}"),
                            None => "Process finished (stopped)".to_string(),
                        };
                        v.session.print(&format!("\r\n\x1b[90m{line}\x1b[0m\r\n"));
                        use crate::sounds::{SoundEvent, event};
                        match code {
                            Some(0) => event(SoundEvent::RunSucceeded),
                            Some(_) => event(SoundEvent::RunFailed),
                            None => {}
                        }
                        let f = tree.frame(t.editor);
                        tree.invalidate(f);
                    }
                    for r in rects {
                        tree.invalidate(r);
                    }
                }
                continue;
            }
            let program = t.program.as_mut().expect("a program on pipes");
            for c in program.poll() {
                let mut doc = t.doc.borrow_mut();
                match c {
                    // A test run's output goes through its reader: its
                    // events fill the tree, the rest shows as output.
                    Chunk::Out(b) if t.tests.is_some() => {
                        let run = t.tests.as_mut().expect("a test run");
                        run.partial.push_str(&String::from_utf8_lossy(&b));
                        while let Some(nl) = run.partial.find('\n') {
                            let line: String = run.partial.drain(..=nl).collect();
                            test_line(run, &mut doc, &line, &t.config.cwd, &self.project);
                        }
                        self.results_version += 1;
                    }
                    Chunk::Out(b) => {
                        doc.write_bytes(&b, Kind::Out);
                        // A tool's console comes forward (D-818).
                        out.show |= t.tool.as_ref().is_some_and(|t| t.on_out);
                    }
                    Chunk::Err(b) => {
                        doc.write_bytes(&b, Kind::Err);
                        out.show |= t.tool.as_ref().is_some_and(|t| t.on_err);
                    }
                    Chunk::System(s) => doc.write(&s, Kind::System),
                    Chunk::Styled(text, ext) => match (&self.highlighter, waker) {
                        // Plain now, its colours from a worker (D-838):
                        // a big response never holds the UI thread.
                        (Some(h), Some(w)) => {
                            let region = doc.write_styled_later(&text, &ext);
                            self.highlight_jobs += 1;
                            let job = self.highlight_jobs;
                            self.highlighting.push((job, Rc::downgrade(&t.doc), region));
                            let tx = self
                                .highlighted
                                .get_or_insert_with(std::sync::mpsc::channel)
                                .0
                                .clone();
                            let (h, w) = (h.clone(), w.clone());
                            let _ = std::thread::Builder::new()
                                .name("console highlight".into())
                                .spawn(move || {
                                    let _ = tx.send((job, h(&ext, &text)));
                                    w.wake();
                                });
                        }
                        _ => doc.write_styled(&text, &ext, self.styler.as_ref()),
                    },
                    Chunk::Link(text, target) => doc.write_hyperlink(&text, &target),
                    Chunk::Edit(path, f) => out.edits.push((path, f)),
                    Chunk::Exit(code) => {
                        t.exited = true;
                        self.exits.insert(t.key(), code);
                        if let Some(run) = t.tests.as_mut() {
                            let rest = std::mem::take(&mut run.partial);
                            if !rest.is_empty() {
                                test_line(run, &mut doc, &rest, &t.config.cwd, &self.project);
                            }
                            run.tree.borrow_mut().finish_with(code);
                            self.results_version += 1;
                            // Test History (S22): kept, unless stopped.
                            if code.is_some() {
                                // Through `doc`: it's borrowed already.
                                let output = doc.text_from(0);
                                if let Err(e) = crate::test_history::save(
                                    &self.project,
                                    &t.config.name,
                                    &run.tree.borrow(),
                                    &output,
                                ) {
                                    out.notice = Some(format!("Can't keep the test run: {e}"));
                                }
                            }
                        }
                        // Its sound (D-377): tests by their results, a
                        // program by its exit code; none when stopped.
                        {
                            use crate::sounds::{SoundEvent, event};
                            match (&t.tests, code) {
                                (_, None) => {}
                                (Some(run), Some(code)) => {
                                    let c = run.tree.borrow().counts();
                                    let failed = c.failed > 0 || code != 0;
                                    event(if failed {
                                        SoundEvent::TestsFailed
                                    } else {
                                        SoundEvent::TestsPassed
                                    });
                                    self.history_labels.push(if failed {
                                        format!("Tests failed: {}", t.config.name)
                                    } else {
                                        format!("Tests passed: {}", t.config.name)
                                    });
                                }
                                (None, Some(0)) => event(SoundEvent::RunSucceeded),
                                (None, Some(_)) => event(SoundEvent::RunFailed),
                            }
                        }
                        // A task says how it went itself (D-801), unless
                        // stopped.
                        let task = t.config.task.is_some();
                        let line = match code {
                            _ if task && code.is_some() => String::new(),
                            Some(code) => format!("Process finished with exit code {code}"),
                            None if task => "Stopped".to_string(),
                            None => "Process finished (stopped)".to_string(),
                        };
                        if !line.is_empty() {
                            if doc.lines.last().is_some_and(|l| !l.is_empty()) {
                                doc.write("\n", Kind::System);
                            }
                            doc.write(&format!("\n{line}\n"), Kind::System);
                        }
                    }
                }
            }
            show_changes(tree, t.editor, &t.doc);
            if let Some(run) = t.tests.as_mut() {
                let ask = sync_tests(
                    tree,
                    run,
                    t.editor,
                    (self.hide_passed, self.hide_ignored),
                    self.test_prefs,
                );
                match ask {
                    Some(TestAsk::Toggles(i)) => match i {
                        0 => self.hide_passed = !self.hide_passed,
                        1 => self.hide_ignored = !self.hide_ignored,
                        4 => settings_at = Some(run.toggles),
                        5 => history_at = Some(run.toggles),
                        _ => run.tree.borrow_mut().set_all_expanded(i == 2),
                    },
                    // Where the reader says the test is, else found by
                    // its name.
                    Some(TestAsk::Open(name)) => match run.reader.location(&name) {
                        Some(place) => out.goto_place = Some(place),
                        None => out.goto_test = Some(name),
                    },
                    // Open Source at Exception (S19).
                    Some(TestAsk::OpenPlace(p, l)) => out.goto_place = Some((p, l)),
                    Some(TestAsk::Diff(node)) => out.diff = node_diff(&run.tree.borrow(), node),
                    Some(TestAsk::Menu(node, pos)) => {
                        let tree_ = run.tree.borrow();
                        let n = &tree_.nodes[node];
                        let tests: Vec<String> = tree_
                            .tests_under(node)
                            .into_iter()
                            .map(|i| tree_.nodes[i].full.clone())
                            .collect();
                        let label = if node == 0 {
                            t.config.name.clone()
                        } else {
                            n.label.clone()
                        };
                        let full = n.full.clone();
                        let diff = node_diff(&tree_, node);
                        drop(tree_);
                        let place = run.reader.location(&full);
                        menus.push((pos, tests, label, full, diff, place));
                    }
                    None => {}
                }
            }
            // A click on a link opens it: in the run's console, or the
            // selected test's (D-632).
            let take = |tree: &mut WidgetTree, editor: WidgetId| {
                tree.get_mut_quiet::<EditorView>(editor)
                    .map(|e| {
                        e.take_clicks()
                            .into_iter()
                            .map(|at| {
                                let (line, col) = e.buffer.char_to_line_col(at);
                                (line, e.buffer.line(line).to_string(), col)
                            })
                            .collect::<Vec<_>>()
                    })
                    .unwrap_or_default()
            };
            let mut clicks: Vec<(bool, usize, String, usize)> = take(tree, t.editor)
                .into_iter()
                .map(|(r, l, c)| (false, r, l, c))
                .collect();
            if let Some(run) = &t.tests {
                clicks.extend(
                    take(tree, run.node_editor)
                        .into_iter()
                        .map(|(r, l, c)| (true, r, l, c)),
                );
            }
            for (node_console, row, line, col) in clicks {
                // A task's own links (D-801): a file to open (a run with
                // tests too: an HTTP run's response file).
                if !node_console {
                    let target = t.doc.borrow().hyperlink_at(row, col).map(str::to_string);
                    if let Some(p) = target.as_deref().and_then(|s| s.strip_prefix("open:")) {
                        out.open.push(std::path::PathBuf::from(p));
                        continue;
                    }
                }
                // `<Click to see difference>`: View Difference.
                if let Some(run) = &t.tests {
                    let doc = if node_console { &run.node_doc } else { &t.doc };
                    let target = doc.borrow().hyperlink_at(row, col).map(str::to_string);
                    if let Some(name) = target {
                        let tree_ = run.tree.borrow();
                        if let Some(i) = tree_.index_of(&name) {
                            out.diff = node_diff(&tree_, i);
                        }
                        continue;
                    }
                }
                match t.styles.link_at(&line, col) {
                    Some(LinkTarget::Url(u)) => {
                        oxide_ui::open_url(&u);
                    }
                    Some(LinkTarget::File { path, line, col }) => {
                        if let Some(h) = &handle {
                            let p = t.styles.resolve(&path);
                            match line {
                                Some(l) => h.open_at(
                                    p,
                                    (l.saturating_sub(1), col.unwrap_or(1).saturating_sub(1)),
                                ),
                                None => h.open(p),
                            }
                        }
                    }
                    None => {}
                }
            }
        }
        // Test Runner Settings (D-634), IntelliJ's: Set Auto-Test Delay ▸
        // 1s to 10s, the current one checked.
        if let Some((menu, chosen)) = self.settings_menu.take() {
            match chosen.get() {
                // Sorting and the options (S19).
                Some(id) if id >= PREF_ROW => {
                    tree.close_overlay(menu);
                    out.test_pref = Some(id - PREF_ROW);
                }
                Some(id) if id >= SORT_ROW => {
                    tree.close_overlay(menu);
                    use crate::test_runner::Sort;
                    out.test_sort = [Sort::Run, Sort::Name, Sort::Duration]
                        .get(id - SORT_ROW)
                        .copied();
                }
                Some(secs) => {
                    tree.close_overlay(menu);
                    out.autotest_delay = Some(secs as u64);
                }
                None if tree.is_overlay(menu) => self.settings_menu = Some((menu, chosen)),
                None => {}
            }
        }
        if let Some(bar) = settings_at
            && let Some(r) = tree.get_mut_quiet::<IconBar>(bar).map(|b| b.button_rect(4))
        {
            use oxide_ui::kit::widgets::{ContextMenu, MenuRow};
            let delays = (1..=AUTOTEST_DELAYS)
                .map(|s| {
                    let row = MenuRow::new(format!("{s}s"), s as usize);
                    if s == self.autotest_delay {
                        row.icon(oxide_ui::icons::actions_checked()).into()
                    } else {
                        row.into()
                    }
                })
                .collect();
            use crate::test_runner::{PREF_KEYS, Sort};
            use oxide_ui::kit::widgets::MenuEntry;
            let check = |row: MenuRow, on: bool| -> MenuEntry {
                if on {
                    row.icon(oxide_ui::icons::actions_checked()).into()
                } else {
                    row.into()
                }
            };
            let p = self.test_prefs;
            let mut entries: Vec<MenuEntry> = vec![
                check(
                    MenuRow::new("Sort Alphabetically", SORT_ROW + 1),
                    p.sort == Sort::Name,
                ),
                check(
                    MenuRow::new("Sort by Duration", SORT_ROW + 2),
                    p.sort == Sort::Duration,
                ),
                MenuEntry::Separator,
            ];
            for (i, (_, title)) in PREF_KEYS.iter().enumerate() {
                entries.push(check(MenuRow::new(*title, PREF_ROW + i), p.get(i)));
            }
            entries.push(MenuEntry::Separator);
            entries.push(MenuRow::submenu("Set Auto-Test Delay", delays).into());
            let chosen: Rc<Cell<Option<usize>>> = Rc::default();
            let menu = ContextMenu::show(tree, entries, (r.x, r.y + r.h), chosen.clone());
            self.settings_menu = Some((menu, chosen));
        }
        // Test History (S22): the runs kept, the newest first; one
        // chosen opens in a tab of its own.
        if let Some((menu, chosen, entries)) = self.history_menu.take() {
            match chosen.get() {
                Some(i) => {
                    tree.close_overlay(menu);
                    if let Some(e) = entries.get(i) {
                        self.open_history(tree, e, &mut out);
                    }
                }
                None if tree.is_overlay(menu) => self.history_menu = Some((menu, chosen, entries)),
                None => {}
            }
        }
        if let Some(bar) = history_at
            && let Some(r) = tree.get_mut_quiet::<IconBar>(bar).map(|b| b.button_rect(5))
        {
            use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
            let entries = crate::test_history::list(&self.project);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64);
            let rows: Vec<MenuEntry> = if entries.is_empty() {
                vec![
                    MenuRow::new("No test runs kept yet", usize::MAX)
                        .enabled(false)
                        .into(),
                ]
            } else {
                entries
                    .iter()
                    .enumerate()
                    .map(|(i, e)| {
                        let icon = if e.failed > 0 {
                            oxide_ui::icons::test_failed()
                        } else {
                            oxide_ui::icons::test_passed()
                        };
                        MenuRow::new(e.title(now), i).icon(icon).into()
                    })
                    .collect()
            };
            let chosen: Rc<Cell<Option<usize>>> = Rc::default();
            let menu = ContextMenu::show(tree, rows, (r.x, r.y + r.h), chosen.clone());
            self.history_menu = Some((menu, chosen, entries));
        }
        // A test's menu: Run, Debug, Go to Source.
        if let Some((pos, tests, label, full, diff, place)) = menus.pop()
            && let Some(tab) = self.selected
        {
            let item =
                |title: String, icon: &oxide_render::Icon| oxide_ui::kit::widgets::PopupItem {
                    label: title,
                    icon: Some(icon.clone()),
                    ..Default::default()
                };
            let mut rows = vec![
                (
                    item(format!("Run '{label}'"), oxide_ui::icons::run_run()),
                    TestMenu::Run(tab, tests.clone(), label.clone()),
                ),
                (
                    item(format!("Debug '{label}'"), oxide_ui::icons::run_debug()),
                    TestMenu::Debug(tab, tests, label),
                ),
                (
                    oxide_ui::kit::widgets::PopupItem {
                        label: "Go to Source".into(),
                        ..Default::default()
                    },
                    TestMenu::GoTo(full, place),
                ),
            ];
            // A failed equality's View Difference (D-623), IntelliJ's.
            if let Some(d) = diff {
                rows.push((
                    oxide_ui::kit::widgets::PopupItem {
                        label: "View Difference".into(),
                        detail: "⌘D".into(),
                        icon: Some(oxide_ui::icons::vcs_diff().clone()),
                        ..Default::default()
                    },
                    TestMenu::Diff(d),
                ));
            }
            let anchor = oxide_render::Rect::new(pos.0, pos.1, 1.0, 1.0);
            self.menu
                .show_items(tree, anchor, rows, Some(0), Placement::Below);
        }
        if let Some(choice) = self.menu.chosen(tree) {
            let (debug, tab, tests, label) = match choice {
                TestMenu::Run(tab, tests, label) => (false, tab, tests, label),
                TestMenu::Debug(tab, tests, label) => (true, tab, tests, label),
                TestMenu::GoTo(name, place) => {
                    match place {
                        Some(p) => out.goto_place = Some(p),
                        None => out.goto_test = Some(name),
                    }
                    (false, usize::MAX, Vec::new(), String::new())
                }
                TestMenu::Diff(d) => {
                    out.diff = Some(d);
                    (false, usize::MAX, Vec::new(), String::new())
                }
            };
            if let Some(t) = self.tabs.get(tab) {
                out.run_tests = Some(RunTests {
                    config: t.config.name.clone(),
                    tests,
                    label,
                    debug,
                    same_tab: false,
                });
            }
        }
        if self.running_now(tree) != self.shown_running {
            self.refresh(tree, bar);
        }
        self.run_toolbar(tree, &mut out);
        out
    }

    /// A run on a pseudo-terminal (D-638), IntelliJ's "Emulate terminal
    /// in output console": the terminal emulator in its tab, the command
    /// line first (grey, italic), its input from a file when redirected.
    fn spawn_terminal(
        &self,
        tree: &mut WidgetTree,
        deck: WidgetId,
        config: &RunConfig,
        command_line: &str,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> std::io::Result<WidgetId> {
        let mut env = config.env.clone();
        env.push(("TERM_PROGRAM".into(), "OxIDE".into()));
        let banner = format!("\x1b[3;90m{command_line}\x1b[0m\r\n");
        let session = oxide_terminal::Session::spawn_program(
            &config.cwd,
            &config.program,
            &config.args,
            &env,
            &config.name,
            Some(&banner),
            wake,
        )?;
        // Redirected input: the file's text typed, then end of input.
        if let Some(path) = &config.input {
            let mut bytes = std::fs::read(path)?;
            bytes.push(0x04);
            session.write(bytes);
        }
        let handle = self.handle.borrow().clone();
        let view = oxide_terminal::TerminalView::new(session).on_open_file(move |path, at| {
            if let Some(h) = &handle {
                match at {
                    Some((l, c)) => h.open_at(path, (l.saturating_sub(1), c.saturating_sub(1))),
                    None => h.open(path),
                }
            }
        });
        Ok(tree.add_child(deck, view))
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
                Some(Tool::AutoTest) => {
                    if let Some(name) = self
                        .selected
                        .and_then(|i| self.tabs.get(i))
                        .filter(|t| t.tests.is_some() && t.tool.is_none())
                        .map(|t| t.config.name.clone())
                    {
                        let on = !self.auto_test.contains(&name);
                        self.set_auto_test(&name, on);
                    }
                }
                Some(Tool::RerunFailed) => {
                    if let Some(t) = self.selected.and_then(|i| self.tabs.get(i))
                        && let Some(run) = &t.tests
                    {
                        let failed = run.tree.borrow().failed();
                        if !failed.is_empty() {
                            out.run_tests = Some(RunTests {
                                config: t.config.name.clone(),
                                tests: failed,
                                label: t.config.name.clone(),
                                debug: false,
                                same_tab: true,
                            });
                        }
                    }
                }
                Some(Tool::Edit) => {
                    out.edit = self
                        .selected
                        .and_then(|i| self.tabs.get(i))
                        .filter(|t| t.tool.is_none())
                        .map(|t| t.config.name.clone());
                }
                Some(Tool::Debug) => {
                    out.debug = self
                        .selected
                        .and_then(|i| self.tabs.get(i))
                        .filter(|t| t.tool.is_none())
                        .map(|t| t.config.name.clone());
                }
                Some(Tool::Stop) => {
                    self.stop(tree);
                }
                Some(Tool::Find) => self.open_find(tree, bar),
                Some(Tool::ScrollToEnd) => {
                    if let Some(t) = self.selected.and_then(|i| self.tabs.get(i)) {
                        scroll_to_end(tree, t.editor);
                    }
                }
                Some(Tool::Clear) => {
                    if let Some(t) = self.selected.and_then(|i| self.tabs.get_mut(i)) {
                        t.doc.borrow_mut().clear();
                        t.found = None;
                        show_changes(tree, t.editor, &t.doc);
                    }
                    let _ = v;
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
            let Some(t) = self.selected.and_then(|i| self.tabs.get_mut(i)) else {
                continue;
            };
            match r {
                FindRequest::Text(text) => {
                    self.find_text = text;
                    t.found = None;
                    find(tree, t, &self.find_text, true);
                }
                FindRequest::Next(older) => find(tree, t, &self.find_text, older),
                FindRequest::Close => {
                    if let Some((overlay, _)) = self.find_open.take() {
                        tree.close_overlay(overlay);
                    }
                    tree.set_focus(Some(t.editor));
                }
            }
        }
        // Which buttons apply: all with a run shown, Stop while it runs.
        let running = self
            .selected
            .and_then(|i| self.tabs.get(i))
            .is_some_and(|t| !t.exited);
        // A terminal run (D-638) has no console to find in or clear.
        let console = self
            .selected
            .and_then(|i| self.tabs.get(i))
            .is_some_and(|t| t.program.is_some());
        let failures = self
            .selected
            .and_then(|i| self.tabs.get(i))
            .and_then(|t| t.tests.as_ref())
            .is_some_and(|r| !r.tree.borrow().failed().is_empty());
        let tests = self
            .selected
            .and_then(|i| self.tabs.get(i))
            .is_some_and(|t| t.tests.is_some());
        let history = self
            .selected
            .and_then(|i| self.tabs.get(i))
            .is_some_and(|t| t.history);
        // Rerun Automatically shows pressed while on (D-625).
        let auto = self
            .selected
            .and_then(|i| self.tabs.get(i))
            .is_some_and(|t| t.tests.is_some() && self.auto_test.contains(&t.config.name));
        if self.shown_auto != Some(auto) {
            self.shown_auto = Some(auto);
            let i = TOOLS
                .iter()
                .position(|t| *t == Tool::AutoTest)
                .expect("the toggle");
            if let Some(r) = tree
                .get_mut_quiet::<IconBar>(bar)
                .and_then(|b| b.set_on(i, auto))
            {
                tree.invalidate(r);
            }
        }
        let enabled: Vec<bool> = TOOLS
            .iter()
            .map(|t| {
                view.is_some()
                    && match t {
                        // A run from Test History (S22): nothing to run.
                        Tool::Rerun | Tool::Debug | Tool::Edit if history => false,
                        Tool::Stop => running,
                        Tool::RerunFailed => failures && !running && !history,
                        Tool::AutoTest => tests && !history,
                        Tool::Find | Tool::ScrollToEnd | Tool::Clear => console,
                        _ => true,
                    }
            })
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
                window: Default::default(),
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

    fn running_now(&self, _tree: &mut WidgetTree) -> Vec<bool> {
        self.tabs.iter().map(|t| !t.exited).collect()
    }

    /// A run from Test History (S22) in a tab of its own: its results and
    /// console as they ended. Its tab is named for it and keeps nothing
    /// to run again.
    fn open_history(
        &mut self,
        tree: &mut WidgetTree,
        e: &crate::test_history::Entry,
        out: &mut Outcome,
    ) {
        let Some((bar, deck)) = self.ids.get() else {
            return;
        };
        let Some((saved, output)) = crate::test_history::load(&e.path) else {
            out.notice = Some(format!("Can't read the test run {}", e.path.display()));
            return;
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() as i64);
        let when = oxide_git::when(e.time, oxide_ui::local_utc_offset(), now);
        let config = RunConfig {
            name: format!("{} ({when})", e.config),
            cwd: self.project.clone(),
            ..Default::default()
        };
        let doc: Rc<RefCell<ConsoleDoc>> = Rc::default();
        doc.borrow_mut().write(&output, Kind::Out);
        let styles = Rc::new(ConsoleStyles::new(doc.clone(), config.cwd.clone()));
        let input: Rc<RefCell<Vec<Typed>>> = Rc::default();
        let keys = ConsoleKeys {
            typed: input.clone(),
        };
        // Its reader reads nothing: the results are there already.
        struct Kept;
        impl TestOutput for Kept {
            fn line(&mut self, _: &str) -> Option<Vec<TestEvent>> {
                None
            }
        }
        let format: TestFormat = || Box::new(Kept);
        let (view, editor, run) = test_layout(tree, deck, keys, format, styles.clone());
        *run.tree.borrow_mut() = saved;
        let tab = RunTab {
            view,
            editor,
            config,
            program: None,
            exited: true,
            stop_asked: std::cell::Cell::new(false),
            doc,
            styles,
            input,
            found: None,
            format: Some(format),
            tests: Some(run),
            tool: None,
            history: true,
        };
        self.tabs.push(tab);
        let i = self.tabs.len() - 1;
        self.select(tree, bar, i);
        self.refresh(tree, bar);
        out.show = true;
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

/// Stop pressed for a run (S19): the first time it's asked to stop (⌃C,
/// so it can tidy up); again, it's ended at once (SIGKILL).
fn stop_tab(tree: &mut WidgetTree, t: &RunTab) {
    if t.stop_asked.replace(true) {
        match &t.program {
            Some(p) => p.kill(),
            None => {
                if let Some(v) = tree.get_mut_quiet::<oxide_terminal::TerminalView>(t.editor) {
                    v.session.kill();
                }
            }
        }
    } else {
        interrupt(tree, t);
    }
}

/// Ask a run to stop: ⌃C (SIGINT to a program on pipes, the character
/// to a terminal's).
fn interrupt(tree: &mut WidgetTree, t: &RunTab) {
    match &t.program {
        Some(p) => p.interrupt(),
        None => {
            if let Some(v) = tree.get_mut_quiet::<oxide_terminal::TerminalView>(t.editor) {
                v.session.interrupt();
            }
        }
    }
}

/// Bring a console's editor up to its document: lines dropped from the
/// front go, the changed lines and all after are replaced. A view at the
/// end stays at the end (it follows the output); one scrolled up stays.
pub(crate) fn show_changes(tree: &mut WidgetTree, editor: WidgetId, doc: &Rc<RefCell<ConsoleDoc>>) {
    let Some((dropped, from)) = doc.borrow_mut().take_change() else {
        return;
    };
    let h = tree.frame(editor).h;
    let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
        return;
    };
    let lh = e.line_height();
    let bottom = |e: &EditorView| (e.buffer.line_count() as f32 * lh - h).max(0.0);
    let follow = e.scroll_y >= bottom(e) - lh;
    let mut rects = Vec::new();
    if dropped > 0 {
        let lc = e.buffer.line_count();
        let end = if dropped >= lc {
            e.buffer.len_chars()
        } else {
            e.buffer.line_col_to_char(dropped, 0)
        };
        rects.extend(e.apply_edits_keeping_caret(vec![(0..end, String::new())]));
    }
    let doc = doc.borrow();
    let from = from.min(e.buffer.line_count().saturating_sub(1));
    let start = e.buffer.line_col_to_char(from, 0);
    let len = e.buffer.len_chars();
    rects.extend(e.apply_edits_keeping_caret(vec![(start..len, doc.text_from(from))]));
    e.buffer.mark_saved();
    if follow {
        e.set_scroll_y(bottom(e));
        rects.push(tree.frame(editor));
    }
    for r in rects {
        tree.invalidate(r);
    }
}

/// Scroll a console to its last line.
pub(crate) fn scroll_to_end(tree: &mut WidgetTree, editor: WidgetId) {
    let h = tree.frame(editor).h;
    if let Some(e) = tree.get_mut_quiet::<EditorView>(editor) {
        let bottom = (e.buffer.line_count() as f32 * e.line_height() - h).max(0.0);
        e.set_scroll_y(bottom);
    }
    let f = tree.frame(editor);
    tree.invalidate(f);
}

/// Find `text` (any case) in a console: the match above the current one
/// (`older`), or below; without one, the newest. Selects it and scrolls
/// to it.
fn find(tree: &mut WidgetTree, t: &mut RunTab, text: &str, older: bool) {
    let Some(e) = tree.get_mut_quiet::<EditorView>(t.editor) else {
        return;
    };
    if text.is_empty() {
        t.found = None;
        return;
    }
    let hay: Vec<char> = e
        .buffer
        .text()
        .chars()
        .flat_map(char::to_lowercase)
        .collect();
    let needle: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let n = needle.len();
    if n == 0 || hay.len() < n {
        return;
    }
    let at = |i: usize| hay[i..i + n] == needle[..];
    let last = hay.len() - n;
    let hit = match (&t.found, older) {
        (None, _) => (0..=last).rev().find(|&i| at(i)),
        (Some(r), true) => (0..r.start.min(last + 1)).rev().find(|&i| at(i)),
        (Some(r), false) => (r.start + 1..=last).find(|&i| at(i)),
    };
    let Some(start) = hit else { return };
    t.found = Some(start..start + n);
    let (line, col) = e.buffer.utf16_position(start);
    e.go_to(line, col);
    e.buffer.set_caret(start + n, true);
    let f = tree.frame(t.editor);
    tree.invalidate(f);
}

thread_local! {
    /// Every console's editor (S19), to give it the console font; and the
    /// font: (family, ligatures, size, line height).
    static CONSOLES: RefCell<Vec<WidgetId>> = const { RefCell::new(Vec::new()) };
    static CONSOLE_FONT: RefCell<Option<(String, bool, f32, f32)>> = const { RefCell::new(None) };
}

/// The consoles' font (S19): the editor's, or Console Font's. Applied to
/// every console now and to new ones; cheap when nothing changed.
pub fn apply_console_font(tree: &mut WidgetTree, font: (String, bool, f32, f32)) {
    CONSOLE_FONT.with(|f| *f.borrow_mut() = Some(font.clone()));
    let ids: Vec<WidgetId> = CONSOLES.with(|c| {
        let mut c = c.borrow_mut();
        c.retain(|id| tree.contains(*id));
        c.clone()
    });
    for id in ids {
        if let Some(e) = tree.get_mut_quiet::<EditorView>(id)
            && (e.set_typeface(&font.0, font.1) | e.set_font(font.2, font.3))
        {
            let f = tree.frame(id);
            tree.invalidate(f);
            tree.set_needs_layout();
        }
    }
}

/// A console's read-only editor over `styles`' document.
pub(crate) fn console_editor(
    tree: &mut WidgetTree,
    parent: WidgetId,
    styles: Rc<dyn oxide_editor::LineStyles>,
) -> WidgetId {
    let mut e = EditorView::new("", None, Box::new(|_| Vec::new()))
        .plain("")
        .read_only()
        .no_scroll_past_end();
    e.set_minimap(false);
    e.set_line_styles(styles);
    if let Some((family, lig, size, line)) = CONSOLE_FONT.with(|f| f.borrow().clone()) {
        e.set_typeface(&family, lig);
        e.set_font(size, line);
    }
    let id = tree.add_child(parent, e);
    CONSOLES.with(|c| c.borrow_mut().push(id));
    id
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

/// A test run's tab (D-185): the tree under its toggles on the left; on
/// the right the status, a progress strip, and the output (the run's, or
/// the selected test's). Returns the tab's view, its output editor and the
/// test run.
fn test_layout(
    tree: &mut WidgetTree,
    deck: WidgetId,
    keys: ConsoleKeys,
    format: TestFormat,
    styles: Rc<ConsoleStyles>,
) -> (WidgetId, WidgetId, TestRun) {
    let view = tree.add_child(deck, Panel::new(fill(FlexDirection::Row)));
    let pad = |v: f32| oxide_ui::kit::taffy::LengthPercentage::length(v);
    let hairline = |tree: &mut WidgetTree, parent: WidgetId, vertical: bool| {
        let (w, h) = if vertical {
            (Dimension::length(1.0), Dimension::auto())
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
            .background(oxide_ui::theme::SHELL),
        );
    };
    // The tree, under its toggles.
    let left = tree.add_child(
        view,
        Panel::new(Style {
            flex_direction: FlexDirection::Column,
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(340.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }),
    );
    let toggle_row = tree.add_child(
        left,
        Panel::new(Style {
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(2.0),
                right: pad(2.0),
                top: pad(0.0),
                bottom: pad(4.0),
            },
            ..Default::default()
        }),
    );
    let toggle_clicks: Rc<RefCell<Vec<usize>>> = Rc::default();
    let tc = toggle_clicks.clone();
    let toggles = tree.add_child(
        toggle_row,
        IconBar::new(vec![
            (oxide_ui::icons::test_passed().clone(), "Show Passed".into()),
            (
                oxide_ui::icons::test_ignored().clone(),
                "Show Ignored".into(),
            ),
            (
                oxide_ui::icons::general_expand_all().clone(),
                "Expand All".into(),
            ),
            (
                oxide_ui::icons::general_collapse_all().clone(),
                "Collapse All".into(),
            ),
            // IntelliJ's Test Runner Settings (D-634).
            (
                oxide_ui::icons::general_settings().clone(),
                "Test Runner Settings".into(),
            ),
            // And Test History (S22).
            (
                oxide_ui::icons::general_history().clone(),
                "Test History".into(),
            ),
        ])
        .groups(&[2, 2, 2])
        .on_click(move |_, i| tc.borrow_mut().push(i)),
    );
    let (_, doc) = scroll_view(tree, left, fill(FlexDirection::Column));
    let test_tree: Rc<RefCell<TestTree>> = Rc::default();
    // The tree's levels as the test tool names them.
    let splitter = format();
    test_tree.borrow_mut().split = Some(Box::new(move |n| splitter.segments(n)));
    let asks: Rc<RefCell<Vec<TreeAsk>>> = Rc::default();
    let tv = tree.add_child(doc, TestTreeView::new(test_tree.clone(), asks.clone()));
    hairline(tree, view, true);
    // The status, the progress strip, the output.
    let right = tree.add_child(view, Panel::new(fill(FlexDirection::Column)));
    let status_row = tree.add_child(
        right,
        Panel::new(Style {
            flex_shrink: 0.0,
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(8.0),
                right: pad(8.0),
                top: pad(0.0),
                bottom: pad(4.0),
            },
            ..Default::default()
        }),
    );
    let status = tree.add_child(
        status_row,
        Label::new("Running tests…").color(oxide_ui::theme::UI_TEXT),
    );
    let progress = tree.add_child(
        right,
        Progress {
            done: 0.0,
            failed: false,
        },
    );
    let console_box = tree.add_child(right, keys);
    let editor = console_editor(tree, console_box, styles.clone());
    let node_doc: Rc<RefCell<ConsoleDoc>> = Rc::default();
    let node_styles = Rc::new(ConsoleStyles::new(node_doc.clone(), styles.cwd.clone()));
    let node_editor = console_editor(tree, console_box, node_styles);
    tree.set_hidden(node_editor, true);
    let run = TestRun {
        tree: test_tree,
        reader: format(),
        partial: String::new(),
        view: tv,
        toggles,
        status,
        progress,
        asks,
        toggle_clicks,
        shown: 0,
        node_editor,
        node_doc,
        seen: (u64::MAX, false, false, usize::MAX),
        prefs_seen: None,
        finish_seen: false,
    };
    (view, editor, run)
}

/// A node's output, as its own console shows it: each test under it, its
/// name (when more than one) then what it printed (red when it failed).
fn node_output(tree: &TestTree, node: usize, doc: &mut ConsoleDoc) {
    doc.clear();
    let tests = tree.tests_under(node);
    let many = tests.len() > 1;
    for i in tests {
        let n = &tree.nodes[i];
        if many {
            doc.write(&format!("{}\n", n.full), Kind::Command);
        }
        let kind = if n.status == Status::Failed {
            Kind::Err
        } else {
            Kind::Out
        };
        if n.status == Status::Failed && !n.output.is_empty() {
            // A failed comparison with its link (D-632).
            write_failed(doc, &n.full, &n.output, n.failure.as_ref());
        } else if n.output.is_empty() {
            let note = match n.status {
                Status::Passed => "Passed",
                Status::Failed => "Failed",
                Status::Ignored => "Ignored",
                Status::Running => "Running…",
                Status::NotRun => "Not run",
                Status::Terminated => "Terminated",
            };
            doc.write(&format!("{note}\n"), Kind::System);
        } else {
            doc.write_bytes(n.output.as_bytes(), kind);
            if !n.output.ends_with('\n') {
                doc.write("\n", kind);
            }
        }
    }
}

/// What a test run's widgets asked for this frame.
enum TestAsk {
    /// A toggle: Show Passed, Show Ignored, Expand All, Collapse All.
    Toggles(usize),
    /// Go to this test's (or module's) source.
    Open(String),
    /// Go to this place (a failed test's failure, S19).
    OpenPlace(std::path::PathBuf, usize),
    /// A node's menu, at this point.
    Menu(usize, (f32, f32)),
    /// View Difference for a node (D-623).
    Diff(usize),
}

/// A node's failed equality to compare (D-623), if it has one.
fn node_diff(tree: &TestTree, node: usize) -> Option<Diff> {
    let n = tree.nodes.get(node)?;
    let (expected, actual) = n.failure.as_ref()?.compare.clone()?;
    Some((n.full.clone(), expected, actual))
}

/// A line of a test run's standard output: its events into the tree (and
/// a finished test's output into the run's output, red when it failed), or
/// the line itself into the output.
fn test_line(
    run: &mut TestRun,
    doc: &mut ConsoleDoc,
    line: &str,
    cwd: &std::path::Path,
    project: &std::path::Path,
) {
    match run.reader.line(line.trim_end_matches(['\n', '\r'])) {
        Some(events) => {
            for e in events {
                // A failure's line and values (D-622, D-623).
                let failure = match &e {
                    TestEvent::Failed { name, output, .. } => run
                        .reader
                        .failure(name, output, cwd)
                        .map(|f| (name.clone(), f)),
                    _ => None,
                };
                match &e {
                    TestEvent::Passed { output, .. } if !output.is_empty() => {
                        doc.write_bytes(output.as_bytes(), Kind::Out)
                    }
                    TestEvent::Failed { name, output, .. } if !output.is_empty() => {
                        write_failed(doc, name, output, failure.as_ref().map(|(_, f)| f))
                    }
                    TestEvent::Output(text) => doc.write_bytes(text.as_bytes(), Kind::Out),
                    _ => {}
                }
                run.tree.borrow_mut().event(e);
                if let Some((name, f)) = failure {
                    let (location, top) = failure_places(&f, cwd, project);
                    run.tree.borrow_mut().set_failure(&name, f, location, top);
                }
            }
        }
        None => doc.write_bytes(line.as_bytes(), Kind::Out),
    }
}

/// Where a failure is marked, and where its Debug quick fix stops (D-631),
/// as IntelliJ's test stack trace parser: the test's own frame in the
/// project marks its line (the call it failed in); without one, the
/// failure's place if it's in the project, else the first frame that is.
/// Debug stops at the first frame in the project (IntelliJ's top stack
/// trace line), else at the place. Lines and columns 0-based.
#[allow(clippy::type_complexity)]
fn failure_places(
    f: &crate::test_runner::Failure,
    cwd: &std::path::Path,
    project: &std::path::Path,
) -> (
    Option<(std::path::PathBuf, usize, usize)>,
    Option<(std::path::PathBuf, usize)>,
) {
    // In the project, through links (`/tmp` is `/private/tmp` on macOS):
    // as the project's path names it.
    let real_project = project.canonicalize().ok();
    let place = |file: &str, line: usize, col: usize| {
        let found = failure_file(cwd, file)?;
        let found = if found.starts_with(project) {
            found
        } else {
            let real = found.canonicalize().ok()?;
            project.join(real.strip_prefix(real_project.as_ref()?).ok()?)
        };
        Some((found, line.saturating_sub(1), col.saturating_sub(1)))
    };
    let at = f.at.as_ref().and_then(|(file, l, c)| place(file, *l, *c));
    let frames: Vec<(bool, Option<(std::path::PathBuf, usize, usize)>)> = f
        .stack
        .iter()
        .map(|fr| (fr.test, place(&fr.file, fr.line, fr.column)))
        .collect();
    let own = frames.iter().find(|(t, p)| *t && p.is_some());
    let first = frames.iter().find_map(|(_, p)| p.clone());
    let location = own
        .and_then(|(_, p)| p.clone())
        .or_else(|| at.clone())
        .or_else(|| first.clone());
    let top = first.or(at).map(|(p, l, _)| (p, l));
    (location, top)
}

/// A failed test's output (D-632). A failed comparison is printed as
/// IntelliJ prints one: what the test printed, then the failure's
/// message, `Expected :` and `Actual   :` (one-line values), a
/// `<Click to see difference>` link (View Difference) and the rest (where
/// it failed, its backtrace). Other failures as they came, in red.
fn write_failed(
    doc: &mut ConsoleDoc,
    name: &str,
    output: &str,
    failure: Option<&crate::test_runner::Failure>,
) {
    let Some(f) = failure.filter(|f| f.compare.is_some()) else {
        doc.write_bytes(output.as_bytes(), Kind::Err);
        return;
    };
    // What it printed comes before its failure (`thread '…' panicked`).
    let split = output
        .match_indices('\n')
        .map(|(i, _)| i + 1)
        .chain([0])
        .filter(|&i| output[i..].trim_start().starts_with("thread "))
        .min()
        .unwrap_or(output.len());
    let (printed, details) = output.split_at(split);
    let printed = printed.trim_end_matches('\n');
    if !printed.is_empty() {
        doc.write_bytes(printed.as_bytes(), Kind::Out);
        doc.write("\n", Kind::Out);
    }
    doc.write(&format!("\n{}", f.message.trim_end()), Kind::Err);
    if let Some((expected, actual)) = &f.printed
        && !expected.contains('\n')
        && !actual.contains('\n')
    {
        doc.write("\nExpected :", Kind::System);
        doc.write(expected, Kind::Err);
        doc.write("\nActual   :", Kind::System);
        doc.write(actual, Kind::Err);
    }
    doc.write("\n", Kind::Err);
    doc.write_hyperlink("<Click to see difference>", name);
    doc.write("\n\n", Kind::Err);
    doc.write_bytes(details.trim_start_matches('\n').as_bytes(), Kind::Err);
    if !output.ends_with('\n') {
        doc.write("\n", Kind::Err);
    }
}

/// A failure's file on disk (D-622): absolute, or under the run's folder
/// or one above it (Cargo's paths are the workspace's, its tests run in
/// their package).
fn failure_file(cwd: &std::path::Path, file: &str) -> Option<std::path::PathBuf> {
    let p = std::path::Path::new(file);
    if p.is_absolute() {
        return p.is_file().then(|| p.to_path_buf());
    }
    cwd.ancestors().map(|d| d.join(p)).find(|c| c.is_file())
}

/// Keep a test run's widgets current: the tree's rows, the toggles, the
/// status and progress, which console shows (the run's, or the selected
/// node's); and take the tree's and toggles' requests.
fn sync_tests(
    tree: &mut WidgetTree,
    run: &mut TestRun,
    editor: WidgetId,
    (hide_passed, hide_ignored): (bool, bool),
    prefs: crate::test_runner::Prefs,
) -> Option<TestAsk> {
    // The options (S19): the order, and the rows' times and clicks.
    if run.prefs_seen != Some(prefs) {
        run.prefs_seen = Some(prefs);
        {
            let mut t = run.tree.borrow_mut();
            if t.sort != prefs.sort {
                t.sort = prefs.sort;
                t.changes += 1;
            }
        }
        if let Some(v) = tree.get_mut::<TestTreeView>(run.view) {
            v.stats = prefs.inline_stats;
            v.single_click = prefs.single_click;
            v.shaped_clear();
        }
        let f = tree.frame(run.view);
        tree.invalidate(f);
    }
    // Track Running Test, and Select First Failed Test When Finished.
    {
        let t = run.tree.borrow();
        let finished_now = t.finished && !run.finish_seen;
        let pick = if finished_now && prefs.select_first_failed {
            t.first_failed(&t.rows(!hide_passed, !hide_ignored))
        } else if prefs.track_running && !t.finished && t.changes != run.seen.0 {
            t.running_test()
        } else {
            None
        };
        if t.finished {
            run.finish_seen = true;
        }
        drop(t);
        if let Some(n) = pick {
            run.shown = n;
            // Its groups open, so it's a row.
            let mut t = run.tree.borrow_mut();
            let mut p = t.nodes[n].parent;
            while let Some(i) = p {
                if !t.nodes[i].expanded {
                    t.nodes[i].expanded = true;
                    t.changes += 1;
                }
                p = t.nodes[i].parent;
            }
        }
    }
    let mut ask = run
        .toggle_clicks
        .borrow_mut()
        .drain(..)
        .next_back()
        .map(TestAsk::Toggles);
    let asks: Vec<TreeAsk> = run.asks.borrow_mut().drain(..).collect();
    for a in asks {
        match a {
            TreeAsk::Select(i) => run.shown = i,
            TreeAsk::Toggle(i) => run.tree.borrow_mut().toggle(i),
            TreeAsk::Open(i) => {
                let t = run.tree.borrow();
                let n = &t.nodes[i];
                ask = Some(match (&n.location, prefs.open_at_exception) {
                    (Some((p, l, _)), true) => TestAsk::OpenPlace(p.clone(), *l),
                    _ => TestAsk::Open(n.full.clone()),
                });
            }
            TreeAsk::Menu(i, pos) => ask = Some(TestAsk::Menu(i, pos)),
            TreeAsk::Diff(i) => ask = Some(TestAsk::Diff(i)),
        }
    }
    let changes = run.tree.borrow().changes;
    let now = (changes, hide_passed, hide_ignored, run.shown);
    if now == run.seen {
        return ask;
    }
    let shown_changed = now.3 != run.seen.3;
    run.seen = now;
    let t = run.tree.borrow();
    // The rows (the selection kept on its node).
    let rows = t.rows(!hide_passed, !hide_ignored);
    if let Some(v) = tree.get_mut::<TestTreeView>(run.view) {
        // The selection kept on its node, or moved to the one shown.
        let node = if shown_changed {
            Some(run.shown)
        } else {
            v.rows.get(v.selected).map(|r| r.0)
        };
        v.selected = node
            .and_then(|n| rows.iter().position(|r| r.0 == n))
            .unwrap_or(0);
        v.rows = rows;
    }
    // The toggles: Show Passed and Show Ignored pressed while on.
    if let Some(b) = tree.get_mut_quiet::<IconBar>(run.toggles) {
        let rects: Vec<_> = [(0, !hide_passed), (1, !hide_ignored)]
            .into_iter()
            .filter_map(|(i, on)| b.set_on(i, on))
            .collect();
        for r in rects {
            tree.invalidate(r);
        }
    }
    // The status and progress.
    let c = t.counts();
    if let Some(l) = tree.get_mut::<Label>(run.status) {
        l.set_text(t.summary());
    }
    if let Some(p) = tree.get_mut::<Progress>(run.progress) {
        p.done = if c.total == 0 {
            if t.finished { 1.0 } else { 0.0 }
        } else {
            (c.passed + c.failed + c.ignored) as f32 / c.total as f32
        };
        p.failed = c.failed > 0 || t.quit;
    }
    // The output: the run's for the root, else the node's own.
    let node = run.shown;
    if node != 0 {
        node_output(&t, node, &mut run.node_doc.borrow_mut());
    }
    drop(t);
    if shown_changed {
        tree.set_hidden(editor, node != 0);
        tree.set_hidden(run.node_editor, node == 0);
    }
    if node != 0 {
        show_changes(tree, run.node_editor, &run.node_doc);
    }
    // Scroll to Stack Trace (S19): a failed test's console at its failure.
    if shown_changed && prefs.scroll_to_trace && node != 0 {
        let first = run
            .tree
            .borrow()
            .nodes
            .get(node)
            .and_then(|n| n.failure.as_ref())
            .and_then(|f| f.message.lines().next().map(str::to_string))
            .filter(|m| !m.trim().is_empty());
        if let Some(m) = first
            && let Some(e) = tree.get_mut::<EditorView>(run.node_editor)
        {
            let text = e.buffer.text();
            if let Some(line) = text.lines().position(|l| l.contains(m.trim())) {
                e.go_to(line as u32, 0);
            }
        }
    }
    tree.set_needs_layout();
    ask
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A failure's mark and Debug's stop (D-631): the test's own frame in
    /// the project marks it, the first frame in the project is the stop;
    /// places outside the project (the standard library, a dependency)
    /// are passed over.
    #[test]
    fn failures_are_placed_in_the_project() {
        use crate::test_runner::{Failure, Frame};
        let dir = std::env::temp_dir().join(format!("oxide-failure-places-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let project = dir.join("p");
        std::fs::create_dir_all(project.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("dep/src")).unwrap();
        std::fs::write(project.join("src/lib.rs"), "").unwrap();
        std::fs::write(dir.join("dep/src/lib.rs"), "").unwrap();
        let dep = dir.join("dep/src/lib.rs").to_string_lossy().into_owned();
        let frame = |file: &str, line, test| Frame {
            file: file.into(),
            line,
            column: 5,
            test,
        };
        // In a helper of the project, called by the test.
        let f = Failure {
            at: Some(("src/lib.rs".into(), 46, 10)),
            stack: vec![
                frame("/toolchain/library/core/src/option.rs", 2260, false),
                frame("src/lib.rs", 46, false),
                frame("src/lib.rs", 52, true),
            ],
            ..Default::default()
        };
        let lib = project.join("src/lib.rs");
        assert_eq!(
            failure_places(&f, &project, &project),
            (Some((lib.clone(), 51, 4)), Some((lib.clone(), 45)))
        );
        // In a dependency: the test's frame both marks and stops.
        let f = Failure {
            at: Some((dep.clone(), 3, 5)),
            stack: vec![frame(&dep, 3, false), frame("src/lib.rs", 9, true)],
            ..Default::default()
        };
        assert_eq!(
            failure_places(&f, &project, &project),
            (Some((lib.clone(), 8, 4)), Some((lib.clone(), 8)))
        );
        // No backtrace: its place, when it's the project's.
        let f = Failure {
            at: Some(("src/lib.rs".into(), 39, 9)),
            ..Default::default()
        };
        assert_eq!(
            failure_places(&f, &project, &project),
            (Some((lib.clone(), 38, 8)), Some((lib, 38)))
        );
        let f = Failure {
            at: Some((dep, 3, 5)),
            ..Default::default()
        };
        assert_eq!(failure_places(&f, &project, &project), (None, None));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A failed comparison prints as IntelliJ's (D-632): what the test
    /// printed, the message, Expected and Actual, the link to the
    /// difference, then where it failed; the link knows its test.
    #[test]
    fn a_failed_comparison_prints_its_difference_link() {
        let f = crate::test_runner::Failure {
            message: "assertion `left == right` failed\n  left: [3, 4]\n right: [3, 5]".into(),
            compare: Some(("[\n    3,\n    5,\n]".into(), "[\n    3,\n    4,\n]".into())),
            printed: Some(("[3, 5]".into(), "[3, 4]".into())),
            ..Default::default()
        };
        let out = "hello\nthread 'tests::w' panicked at src/lib.rs:39:9:\nassertion `left == right` failed\n  left: [3, 4]\n right: [3, 5]\n";
        let mut doc = ConsoleDoc::default();
        write_failed(&mut doc, "tests::w", out, Some(&f));
        assert_eq!(
            doc.lines,
            [
                "hello",
                "",
                "assertion `left == right` failed",
                "  left: [3, 4]",
                " right: [3, 5]",
                "Expected :[3, 5]",
                "Actual   :[3, 4]",
                "<Click to see difference>",
                "",
                "thread 'tests::w' panicked at src/lib.rs:39:9:",
                "assertion `left == right` failed",
                "  left: [3, 4]",
                " right: [3, 5]",
                "",
            ]
        );
        assert_eq!(doc.hyperlink_at(7, 3), Some("tests::w"));
        assert_eq!(doc.hyperlink_at(6, 3), None);
        // Without a comparison: as it came.
        let mut doc = ConsoleDoc::default();
        write_failed(&mut doc, "tests::w", "boom\n", None);
        assert_eq!(doc.lines, ["boom", ""]);
    }

    /// A tool's run and a configuration's of the same name are apart
    /// (D-841): their own tabs, running states and exits.
    #[test]
    fn a_tools_run_is_apart_from_a_configurations_of_its_name() {
        let mut tree = WidgetTree::new();
        let mut run = Run::default();
        let config = RunConfig {
            name: "Echo".into(),
            program: "echo".into(),
            ..Default::default()
        };
        let (as_config, as_tool) = (RunKey::Config("Echo".into()), RunKey::Tool("Echo".into()));
        run.push_tab_for_tests(&mut tree, config.clone(), None);
        assert_eq!(run.tab_for(&as_tool, false), None, "not the tool's tab");
        assert_eq!(run.tab_for(&as_config, false), Some(0));
        run.push_tab_for_tests(&mut tree, config.clone(), Some(ToolRun::default()));
        assert_eq!(run.tab_for(&as_tool, false), Some(1));
        assert_eq!(run.tab_for(&as_config, false), Some(0));
        run.tabs[0].exited = true;
        assert!(
            !run.is_running(&mut tree, "Echo") && !run.busy("Echo"),
            "the tool's run isn't the configuration's"
        );
        // A tool's exit isn't the configuration's, nor the other way.
        run.start_tool(
            config.clone(),
            StartOptions::default(),
            ToolRun::default(),
            None,
        );
        assert!(run.tool_pending("Echo") && !run.is_pending("Echo"));
        run.start(config.clone(), None);
        run.finish_for_tests("Echo", 3);
        assert_eq!(run.exit_code("Echo"), Some(Some(3)));
        assert_eq!(run.tool_exit_code("Echo"), None, "the tool's still waiting");
        assert!(run.tool_pending("Echo"));
        run.finish_for_tests("Echo", 0);
        assert_eq!(run.tool_exit_code("Echo"), Some(Some(0)));
        assert_eq!(run.exit_code("Echo"), Some(Some(3)));
    }

    /// Closing a running tab (S19): asked about (kept until answered;
    /// Cancel keeps it, Disconnect closes it leaving the program), as
    /// the setting says; an ended one closes at once.
    #[test]
    fn closing_a_running_tab_follows_the_setting() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let bar = tree.add_child(root, Panel::new(Style::default()));
        let deck = tree.add_child(root, Panel::new(Style::default()));
        let mut run = Run::default();
        run.ids.set(Some((bar, deck)));
        let config = RunConfig {
            name: "Server".into(),
            program: "server".into(),
            ..Default::default()
        };
        run.push_tab_for_tests(&mut tree, config.clone(), None);
        run.push_tab_for_tests(&mut tree, config, None);
        run.on_close_running = "ask".into();
        run.requests.borrow_mut().push(TabRequest::Close(0));
        run.sync(&mut tree, None);
        assert_eq!(run.tabs.len(), 2, "kept while asked");
        let asks = run.take_close_asks();
        assert_eq!(asks.len(), 1);
        assert_eq!(asks[0].1, "Server");
        run.answer_close(asks[0].0, None);
        run.sync(&mut tree, None);
        assert_eq!(run.tabs.len(), 2, "Cancel");
        run.answer_close(asks[0].0, Some(false));
        run.sync(&mut tree, None);
        assert_eq!(run.tabs.len(), 1, "Disconnect");
        // Terminate as the setting: no question.
        run.on_close_running = "terminate".into();
        run.requests.borrow_mut().push(TabRequest::Close(0));
        run.sync(&mut tree, None);
        assert!(run.tabs.is_empty());
        assert!(run.take_close_asks().is_empty());
    }

    /// Test History (S22): a kept run opens in a tab of its own, its
    /// results and console as they ended, nothing to run again.
    #[test]
    fn a_kept_test_run_opens_as_it_ended() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let bar = tree.add_child(root, Panel::new(Style::default()));
        let deck = tree.add_child(root, Panel::new(Style::default()));
        let mut run = Run::default();
        run.ids.set(Some((bar, deck)));
        run.project = std::path::PathBuf::from("/p/kept-runs");
        // Its own data folder: no run kept before (a process with the
        // same id may have left one), none another test keeps meanwhile.
        let data = std::env::temp_dir().join(format!("oxide-kept-runs-{}", std::process::id()));
        crate::state::with_test_data_dir(&data, || kept_run_opens(&mut tree, &mut run));
    }

    /// A test run that ends is kept in Test History with its console
    /// (S22), read while `sync` is still writing to that console.
    #[test]
    fn a_test_run_that_ends_is_kept() {
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let bar = tree.add_child(root, Panel::new(Style::default()));
        let deck = tree.add_child(root, Panel::new(Style::default()));
        let mut run = Run::default();
        run.ids.set(Some((bar, deck)));
        run.project = std::path::PathBuf::from("/p/ended-runs");
        let data = std::env::temp_dir().join(format!("oxide-ended-runs-{}", std::process::id()));
        crate::state::with_test_data_dir(&data, || ended_run_is_kept(&mut tree, &mut run, deck));
    }

    fn ended_run_is_kept(tree: &mut WidgetTree, run: &mut Run, deck: WidgetId) {
        struct Reader;
        impl TestOutput for Reader {
            fn line(&mut self, line: &str) -> Option<Vec<TestEvent>> {
                let name = line.strip_prefix("ok ")?.to_string();
                Some(vec![TestEvent::Passed {
                    name,
                    secs: None,
                    output: String::new(),
                }])
            }
        }
        let config = RunConfig {
            name: "All Tests".into(),
            ..Default::default()
        };
        run.push_tab_for_tests(tree, config, None);
        let tab = &mut run.tabs[0];
        let keys = ConsoleKeys {
            typed: tab.input.clone(),
        };
        let (view, editor, tests) =
            test_layout(tree, deck, keys, || Box::new(Reader), tab.styles.clone());
        (tab.view, tab.editor, tab.tests) = (view, editor, Some(tests));
        // Its last line has no newline: read when the run ends.
        let task = crate::console::RunTask::new(|out| {
            out.out("running 2 tests\nok m::a\nok m::b");
            Some(0)
        });
        tab.program = Some(Program::task(&task, Arc::new(|| {})).unwrap());

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !run.tabs[0].exited {
            assert!(std::time::Instant::now() < deadline, "the run never ended");
            let out = run.sync(tree, None);
            assert_eq!(out.notice, None);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(run.exit_code("All Tests"), Some(Some(0)));
        let entries = crate::test_history::list(&run.project);
        assert_eq!(entries.len(), 1);
        assert_eq!((entries[0].passed, entries[0].failed), (2, 0));
        let (_, output) = crate::test_history::load(&entries[0].path).unwrap();
        assert_eq!(output, "running 2 tests\n");
    }

    fn kept_run_opens(tree: &mut WidgetTree, run: &mut Run) {
        let mut kept = TestTree::default();
        kept.event(TestEvent::Started("m::t".into()));
        kept.event(TestEvent::Failed {
            name: "m::t".into(),
            secs: Some(0.1),
            output: "boom\n".into(),
        });
        kept.finish_with(Some(101));
        crate::test_history::save(&run.project, "All Tests", &kept, "running 1 test\n").unwrap();
        let entries = crate::test_history::list(&run.project);
        assert_eq!(entries.len(), 1);
        let mut out = Outcome::default();
        run.open_history(tree, &entries[0], &mut out);
        assert!(out.show);
        let tab = &run.tabs[0];
        assert!(tab.history && tab.exited && tab.program.is_none());
        assert!(
            tab.config.name.starts_with("All Tests ("),
            "{}",
            tab.config.name
        );
        let t = tab.tests.as_ref().unwrap().tree.borrow();
        assert_eq!(t.failed(), kept.failed());
        assert!(t.finished);
        assert_eq!(tab.doc.borrow().text_from(0), "running 1 test\n");
    }

    /// Rerun Automatically (D-625): a change on disk (not Git's own
    /// state) makes a rerun due after the delay, only while it's on for
    /// something; with nothing left to rerun, it's no longer due.
    #[test]
    fn auto_test_is_due_after_a_change() {
        let mut run = Run::default();
        let delay = std::time::Duration::from_secs(60);
        let file = [std::path::PathBuf::from("/p/src/lib.rs")];
        run.files_changed(&file, delay, None);
        assert!(run.auto_due.is_none(), "off for everything");
        run.set_auto_test("unit tests", true);
        assert!(run.auto_test("unit tests"));
        run.files_changed(&[std::path::PathBuf::from("/p/.git/index")], delay, None);
        assert!(run.auto_due.is_none(), "Git's state isn't a change");
        run.files_changed(&file, delay, None);
        assert!(run.auto_due.is_some());
        run.run_auto_tests();
        assert!(run.auto_due.is_some(), "not yet");
        run.files_changed(&file, std::time::Duration::ZERO, None);
        run.run_auto_tests();
        assert!(
            run.auto_due.is_none() && run.pending.is_empty(),
            "no run to repeat"
        );
        run.set_auto_test("unit tests", false);
        assert!(!run.auto_test("unit tests"));
    }
}
