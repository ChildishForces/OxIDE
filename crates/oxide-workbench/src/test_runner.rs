//! The test runner (D-185), IntelliJ's: a run whose configuration runs
//! tests shows a tree of them beside its output: a node per module
//! segment, each test running (a spinner), passed, failed or ignored, with
//! its time; the status above the output ("Tests passed: 3 of 3 tests –
//! 5 ms"); selecting a node shows its output. The language turns its test
//! tool's output into `TestEvent`s (`TestOutput`); the platform never
//! parses it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

use oxide_render::{Icon, Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, Style};
use oxide_ui::kit::widgets::ui_style;
use oxide_ui::kit::{AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, actions};
use oxide_ui::theme;
use winit::event::MouseButton;

/// What a test run reports, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum TestEvent {
    /// A suite (a test binary) starts with this many tests.
    SuiteStarted(usize),
    Started(String),
    Passed {
        name: String,
        secs: Option<f64>,
        output: String,
    },
    Failed {
        name: String,
        secs: Option<f64>,
        output: String,
    },
    Ignored(String),
    /// Text for the run's output that's no test's (a test tool's own lines
    /// in its structured format: Go's `ok  pkg 0.2s`, D-412).
    Output(String),
}

/// Reads a test tool's standard output a line at a time: the events in a
/// line, or `None` for a line that isn't the tool's (it shows as output).
pub trait TestOutput {
    fn line(&mut self, line: &str) -> Option<Vec<TestEvent>>;

    /// What a failed test's output says of its failure (D-622): where it
    /// failed and why, its stack, and an equality assertion's two sides.
    /// `cwd` is the run's folder (a tool may read the sources to place
    /// what it printed, D-631).
    fn failure(&self, _name: &str, _output: &str, _cwd: &std::path::Path) -> Option<Failure> {
        None
    }

    /// Where a test is, when its reader knows (the tests a task reports
    /// with their places, D-830): a file and its 0-based line. Go to
    /// Source uses it before looking the name up among the ▶s.
    fn location(&self, _name: &str) -> Option<(std::path::PathBuf, usize)> {
        None
    }

    /// The tree's levels for a test's name (its groups, then the test);
    /// by default its `::`-separated segments.
    fn segments(&self, name: &str) -> Vec<String> {
        name.split("::").map(str::to_string).collect()
    }
}

/// Why and where a test failed (D-622), from its output.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Failure {
    /// The failing line as the output names it: a path (relative to the
    /// run's folder or one above it, or absolute), 1-based line and column.
    pub at: Option<(String, usize, usize)>,
    /// The message (the assertion's), for the line's mark.
    pub message: String,
    /// An equality assertion's expected and actual values (View
    /// Difference, D-623).
    pub compare: Option<(String, String)>,
    /// The same, as the output printed them (one line each: the
    /// console's `Expected :` and `Actual   :` lines, D-632).
    pub printed: Option<(String, String)>,
    /// The stack where it failed, innermost first (D-631): the test's own
    /// frame marks its line when the failure's place is elsewhere, and the
    /// first frame in the project is where Debug stops.
    pub stack: Vec<Frame>,
}

/// A frame of a failed test's stack (D-631).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// As the output names it: relative to the run's folder (or one above
    /// it), or absolute; 1-based line and column.
    pub file: String,
    pub line: usize,
    pub column: usize,
    /// The test function's own frame.
    pub test: bool,
}

/// Makes a reader for a run (a configuration type's, for its values).
pub type TestFormat = fn() -> Box<dyn TestOutput>;

/// Where a test is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    NotRun,
    Running,
    Passed,
    Failed,
    Ignored,
    /// The run ended before it did.
    Terminated,
}

impl Status {
    fn icon(self) -> Option<&'static Icon> {
        use oxide_ui::icons as i;
        Some(match self {
            Status::NotRun => i::test_not_run(),
            Status::Running => return None,
            Status::Passed => i::test_passed(),
            Status::Failed => i::test_failed(),
            Status::Ignored => i::test_ignored(),
            Status::Terminated => i::test_terminated(),
        })
    }
}

/// A node: the root, a module segment, or a test.
#[derive(Clone, Debug)]
pub struct Node {
    /// Its segment (the root's is empty).
    pub label: String,
    /// The test's full name, or the module path.
    pub full: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    /// A test (not a group).
    pub test: bool,
    pub status: Status,
    pub secs: Option<f64>,
    pub output: String,
    pub expanded: bool,
    /// A failed test's failure (D-622), and its line's file found on disk:
    /// the path, 0-based line and column.
    pub failure: Option<Failure>,
    pub location: Option<(std::path::PathBuf, usize, usize)>,
    /// Where Debug stops for it (D-631): the first place of its failure
    /// in the project, 0-based line.
    pub top: Option<(std::path::PathBuf, usize)>,
}

/// How the tree's rows are ordered (S19, IntelliJ's Sort Alphabetically
/// and Sort by Duration): as they ran, by name, or slowest first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Run,
    Name,
    Duration,
}

impl Sort {
    pub fn key(self) -> &'static str {
        match self {
            Sort::Run => "run",
            Sort::Name => "name",
            Sort::Duration => "duration",
        }
    }

    pub fn from_key(k: &str) -> Sort {
        match k {
            "name" => Sort::Name,
            "duration" => Sort::Duration,
            _ => Sort::Run,
        }
    }
}

/// The test runner's options (S19, IntelliJ's Test Runner Settings), as
/// set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    pub sort: Sort,
    /// Track Running Test: the test running is selected as the run goes.
    pub track_running: bool,
    /// Show Inline Statistics: each row's time.
    pub inline_stats: bool,
    /// Scroll to Stack Trace: a failed test's console opens at its failure.
    pub scroll_to_trace: bool,
    /// Open Source at Exception: Go to Source on a failed test goes to its
    /// failure's line.
    pub open_at_exception: bool,
    /// Navigate with Single Click.
    pub single_click: bool,
    /// Select First Failed Test When Finished.
    pub select_first_failed: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            sort: Sort::Run,
            track_running: true,
            inline_stats: true,
            scroll_to_trace: false,
            open_at_exception: false,
            single_click: false,
            select_first_failed: false,
        }
    }
}

/// The options' settings (S19), with their titles in the menu.
pub const PREF_KEYS: [(&str, &str); 6] = [
    ("test.track_running", "Track Running Test"),
    ("test.inline_stats", "Show Inline Statistics"),
    ("test.scroll_to_trace", "Scroll to Stack Trace"),
    ("test.open_at_exception", "Open Source at Exception"),
    ("test.single_click", "Navigate with Single Click"),
    (
        "test.select_first_failed",
        "Select First Failed Test When Finished",
    ),
];
pub const SORT_KEY: &str = "test.sort";

impl Prefs {
    pub fn from_settings(s: &crate::settings::Settings) -> Self {
        Self {
            sort: Sort::from_key(&s.text(SORT_KEY)),
            track_running: s.bool(PREF_KEYS[0].0),
            inline_stats: s.bool(PREF_KEYS[1].0),
            scroll_to_trace: s.bool(PREF_KEYS[2].0),
            open_at_exception: s.bool(PREF_KEYS[3].0),
            single_click: s.bool(PREF_KEYS[4].0),
            select_first_failed: s.bool(PREF_KEYS[5].0),
        }
    }

    /// Option `i` of [`PREF_KEYS`].
    pub fn get(&self, i: usize) -> bool {
        [
            self.track_running,
            self.inline_stats,
            self.scroll_to_trace,
            self.open_at_exception,
            self.single_click,
            self.select_first_failed,
        ][i]
    }
}

/// Splits a test's name into the tree's levels.
pub type Split = Box<dyn Fn(&str) -> Vec<String>>;

/// A run's tests.
pub struct TestTree {
    pub nodes: Vec<Node>,
    by_name: HashMap<String, usize>,
    /// Tests expected (from the suites' counts) and done.
    pub expected: usize,
    /// The run is over (its process ended).
    pub finished: bool,
    started: Instant,
    /// Wall time when finished.
    pub elapsed: Option<f64>,
    /// Counts changes (events, opening and closing), for views.
    pub changes: u64,
    /// The levels of a test's name (`TestOutput::segments`); `None`: its
    /// `::`-separated segments.
    pub split: Option<Split>,
    /// The run's process failed without running a test (its tool missing,
    /// a build error): IntelliJ's "Test framework quit unexpectedly".
    pub quit: bool,
    /// How rows are ordered (S19).
    pub sort: Sort,
}

impl Default for TestTree {
    fn default() -> Self {
        Self {
            nodes: vec![Node {
                label: "Test Results".into(),
                full: String::new(),
                parent: None,
                children: Vec::new(),
                test: false,
                status: Status::Running,
                secs: None,
                output: String::new(),
                expanded: true,
                failure: None,
                location: None,
                top: None,
            }],
            by_name: HashMap::new(),
            expected: 0,
            finished: false,
            started: Instant::now(),
            elapsed: None,
            changes: 0,
            split: None,
            quit: false,
            sort: Sort::Run,
        }
    }
}

/// Counts of tests by status.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
    pub running: usize,
    pub total: usize,
}

/// A status's word in saved runs (S22: test history).
fn status_word(s: Status) -> &'static str {
    match s {
        Status::NotRun => "not_run",
        Status::Running => "running",
        Status::Passed => "passed",
        Status::Failed => "failed",
        Status::Ignored => "ignored",
        Status::Terminated => "terminated",
    }
}

fn status_of(w: &str) -> Status {
    match w {
        "passed" => Status::Passed,
        "failed" => Status::Failed,
        "ignored" => Status::Ignored,
        "terminated" | "running" => Status::Terminated,
        _ => Status::NotRun,
    }
}

impl TestTree {
    /// The finished run as JSON (S22: Test History): its nodes, with their
    /// outputs and failures, and its time.
    pub fn to_json(&self) -> serde_json::Value {
        use serde_json::json;
        let pair = |p: &Option<(String, String)>| p.as_ref().map(|(a, b)| json!([a, b]));
        json!({
            "elapsed": self.elapsed,
            "quit": self.quit,
            "nodes": self.nodes.iter().map(|n| json!({
                "label": n.label,
                "full": n.full,
                "parent": n.parent,
                "children": n.children,
                "test": n.test,
                "status": status_word(n.status),
                "secs": n.secs,
                "output": n.output,
                "failure": n.failure.as_ref().map(|f| json!({
                    "at": f.at.as_ref().map(|(p, l, c)| json!([p, l, c])),
                    "message": f.message,
                    "compare": pair(&f.compare),
                    "printed": pair(&f.printed),
                    "stack": f.stack.iter().map(|s| json!([s.file, s.line, s.column, s.test])).collect::<Vec<_>>(),
                })),
                "location": n.location.as_ref().map(|(p, l, c)| json!([p, l, c])),
            })).collect::<Vec<_>>(),
        })
    }

    /// A run saved by [`Self::to_json`], finished as it was.
    pub fn from_json(v: &serde_json::Value) -> Option<Self> {
        let str_of = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
        let pair = |v: &serde_json::Value| {
            let a = v.as_array()?;
            Some((str_of(a.first()?), str_of(a.get(1)?)))
        };
        let nodes: Vec<Node> = v["nodes"]
            .as_array()?
            .iter()
            .map(|n| Node {
                label: str_of(&n["label"]),
                full: str_of(&n["full"]),
                parent: n["parent"].as_u64().map(|p| p as usize),
                children: n["children"]
                    .as_array()
                    .map(|c| {
                        c.iter()
                            .filter_map(|i| i.as_u64())
                            .map(|i| i as usize)
                            .collect()
                    })
                    .unwrap_or_default(),
                test: n["test"].as_bool().unwrap_or(false),
                status: status_of(n["status"].as_str().unwrap_or_default()),
                secs: n["secs"].as_f64(),
                output: str_of(&n["output"]),
                expanded: n["parent"].is_null(),
                failure: n["failure"].as_object().map(|f| Failure {
                    at: f.get("at").and_then(|a| {
                        let a = a.as_array()?;
                        Some((
                            str_of(&a[0]),
                            a[1].as_u64()? as usize,
                            a[2].as_u64()? as usize,
                        ))
                    }),
                    message: f.get("message").map(str_of).unwrap_or_default(),
                    compare: f.get("compare").and_then(pair),
                    printed: f.get("printed").and_then(pair),
                    stack: f
                        .get("stack")
                        .and_then(|s| s.as_array())
                        .map(|s| {
                            s.iter()
                                .filter_map(|f| {
                                    let f = f.as_array()?;
                                    Some(Frame {
                                        file: str_of(f.first()?),
                                        line: f.get(1)?.as_u64()? as usize,
                                        column: f.get(2)?.as_u64()? as usize,
                                        test: f.get(3)?.as_bool()?,
                                    })
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                }),
                location: n["location"].as_array().and_then(|a| {
                    Some((
                        std::path::PathBuf::from(a.first()?.as_str()?),
                        a.get(1)?.as_u64()? as usize,
                        a.get(2)?.as_u64()? as usize,
                    ))
                }),
                top: None,
            })
            .collect();
        let mut t = Self {
            nodes,
            ..Self::default()
        };
        // Children indices must name nodes, parents too.
        let n = t.nodes.len();
        if t.nodes.is_empty()
            || t.nodes
                .iter()
                .any(|x| x.children.iter().any(|&c| c >= n) || x.parent.is_some_and(|p| p >= n))
        {
            return None;
        }
        t.by_name = t
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, x)| x.test)
            .map(|(i, x)| (x.full.clone(), i))
            .collect();
        t.finished = true;
        t.elapsed = v["elapsed"].as_f64();
        t.quit = v["quit"].as_bool().unwrap_or(false);
        t.changes += 1;
        Some(t)
    }
    /// The node for test `name`, made (with its module groups) if new.
    fn test(&mut self, name: &str) -> usize {
        if let Some(&i) = self.by_name.get(name) {
            return i;
        }
        let segs: Vec<String> = match &self.split {
            Some(f) => f(name),
            None => name.split("::").map(str::to_string).collect(),
        };
        let mut parent = 0;
        let mut path = String::new();
        for (k, seg) in segs.iter().enumerate() {
            if !path.is_empty() {
                path.push_str("::");
            }
            path.push_str(seg);
            let last = k == segs.len() - 1;
            // A test's full name is its own, whatever its levels.
            if last {
                path = name.to_string();
            }
            let found = self.nodes[parent]
                .children
                .iter()
                .copied()
                .find(|&c| self.nodes[c].label == *seg && self.nodes[c].test == last);
            parent = match found {
                Some(c) => c,
                None => {
                    let i = self.nodes.len();
                    self.nodes.push(Node {
                        label: seg.to_string(),
                        full: path.clone(),
                        parent: Some(parent),
                        children: Vec::new(),
                        test: last,
                        status: Status::NotRun,
                        secs: None,
                        output: String::new(),
                        expanded: true,
                        failure: None,
                        location: None,
                        top: None,
                    });
                    self.nodes[parent].children.push(i);
                    i
                }
            };
        }
        self.by_name.insert(name.to_string(), parent);
        parent
    }

    /// Take an event: tests appear, start, pass, fail (their way opened)
    /// or are ignored; groups follow.
    pub fn event(&mut self, e: TestEvent) {
        match e {
            TestEvent::SuiteStarted(n) => self.expected += n,
            TestEvent::Started(name) => {
                let i = self.test(&name);
                self.nodes[i].status = Status::Running;
            }
            TestEvent::Passed { name, secs, output } => {
                let i = self.test(&name);
                let n = &mut self.nodes[i];
                (n.status, n.secs, n.output) = (Status::Passed, secs, output);
                (n.failure, n.location, n.top) = (None, None, None);
            }
            TestEvent::Failed { name, secs, output } => {
                let i = self.test(&name);
                let n = &mut self.nodes[i];
                (n.status, n.secs, n.output) = (Status::Failed, secs, output);
                // A failure opens its way.
                let mut p = self.nodes[i].parent;
                while let Some(j) = p {
                    self.nodes[j].expanded = true;
                    p = self.nodes[j].parent;
                }
            }
            TestEvent::Ignored(name) => {
                let i = self.test(&name);
                self.nodes[i].status = Status::Ignored;
            }
            TestEvent::Output(_) => return,
        }
        self.roll_up();
    }

    /// The run's process ended with `code` (`None`: stopped): as
    /// [`Self::finish`], and a failure without a test run is the tool
    /// quitting.
    pub fn finish_with(&mut self, code: Option<i32>) {
        self.quit = code.is_some_and(|c| c != 0) && self.nodes.len() == 1;
        self.finish();
    }

    /// The run's process ended: what never finished is terminated.
    pub fn finish(&mut self) {
        self.finished = true;
        self.elapsed = Some(self.started.elapsed().as_secs_f64());
        for n in &mut self.nodes {
            if n.test && matches!(n.status, Status::Running | Status::NotRun) {
                n.status = Status::Terminated;
            }
        }
        self.roll_up();
    }

    /// Test `name`'s failure (D-622) and where its line is on disk.
    /// A test's node, by its full name.
    pub fn index_of(&self, name: &str) -> Option<usize> {
        self.by_name.get(name).copied()
    }

    pub fn set_failure(
        &mut self,
        name: &str,
        failure: Failure,
        location: Option<(std::path::PathBuf, usize, usize)>,
        top: Option<(std::path::PathBuf, usize)>,
    ) {
        if let Some(&i) = self.by_name.get(name) {
            self.nodes[i].failure = Some(failure);
            self.nodes[i].location = location;
            self.nodes[i].top = top;
            self.changes += 1;
        }
    }

    /// Open or close a group.
    pub fn toggle(&mut self, i: usize) {
        if let Some(n) = self.nodes.get_mut(i).filter(|n| !n.test) {
            n.expanded = !n.expanded;
            self.changes += 1;
        }
    }

    /// Groups' status and time from their tests'.
    fn roll_up(&mut self) {
        self.changes += 1;
        for i in (0..self.nodes.len()).rev() {
            if self.nodes[i].test {
                continue;
            }
            let kids: Vec<(Status, Option<f64>)> = self.nodes[i]
                .children
                .iter()
                .map(|&c| (self.nodes[c].status, self.nodes[c].secs))
                .collect();
            let any = |s: Status| kids.iter().any(|k| k.0 == s);
            let status = if any(Status::Failed) {
                Status::Failed
            } else if any(Status::Terminated) {
                Status::Terminated
            } else if any(Status::Running) || (i == 0 && !self.finished) {
                Status::Running
            } else if !kids.is_empty() && kids.iter().all(|k| k.0 == Status::Ignored) {
                Status::Ignored
            } else if kids.is_empty() {
                if self.finished && i == 0 && self.quit {
                    Status::Terminated
                } else if self.finished {
                    Status::Passed
                } else {
                    Status::Running
                }
            } else {
                Status::Passed
            };
            self.nodes[i].status = status;
            let secs: f64 = kids.iter().filter_map(|k| k.1).sum();
            self.nodes[i].secs = (secs > 0.0).then_some(secs);
        }
    }

    pub fn counts(&self) -> Counts {
        let mut c = Counts::default();
        for n in self.nodes.iter().filter(|n| n.test) {
            c.total += 1;
            match n.status {
                Status::Passed => c.passed += 1,
                Status::Failed => c.failed += 1,
                Status::Ignored => c.ignored += 1,
                Status::Running => c.running += 1,
                _ => {}
            }
        }
        c.total = c.total.max(self.expected);
        c
    }

    /// The status line, IntelliJ's.
    pub fn summary(&self) -> String {
        let c = self.counts();
        let time = self
            .nodes
            .first()
            .and_then(|r| r.secs)
            .map(|s| format!(" – {}", duration(s)))
            .unwrap_or_default();
        let tests = |n: usize| if n == 1 { "test" } else { "tests" };
        if !self.finished {
            return format!(
                "Running tests… {} of {}",
                c.passed + c.failed + c.ignored,
                c.total
            );
        }
        if c.failed > 0 {
            format!(
                "Tests failed: {}, passed: {} of {} {}{time}",
                c.failed,
                c.passed,
                c.total,
                tests(c.total)
            )
        } else if c.total == 0 && self.quit {
            "Test framework quit unexpectedly".into()
        } else if c.total == 0 {
            "No tests were run".into()
        } else {
            let ignored = if c.ignored > 0 {
                format!(", ignored: {}", c.ignored)
            } else {
                String::new()
            };
            format!(
                "Tests passed: {} of {} {}{ignored}{time}",
                c.passed,
                c.total,
                tests(c.total)
            )
        }
    }

    /// The failed tests' full names (Rerun Failed Tests).
    pub fn failed(&self) -> Vec<String> {
        self.nodes
            .iter()
            .filter(|n| n.test && n.status == Status::Failed)
            .map(|n| n.full.clone())
            .collect()
    }

    /// Every test's latest status, by full name (the gutter's marks).
    pub fn statuses(&self) -> impl Iterator<Item = (&str, Status)> {
        self.nodes
            .iter()
            .filter(|n| n.test)
            .map(|n| (n.full.as_str(), n.status))
    }

    /// The tests under node `i` (itself, if a test).
    pub fn tests_under(&self, i: usize) -> Vec<usize> {
        if self.nodes[i].test {
            return vec![i];
        }
        self.nodes[i]
            .children
            .iter()
            .flat_map(|&c| self.tests_under(c))
            .collect()
    }

    /// The visible rows: (node, depth), the root first, closed groups'
    /// children hidden, and passed or ignored tests unless shown.
    pub fn rows(&self, show_passed: bool, show_ignored: bool) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        self.walk(0, 0, show_passed, show_ignored, &mut out);
        out
    }

    fn walk(&self, i: usize, depth: usize, sp: bool, si: bool, out: &mut Vec<(usize, usize)>) {
        let n = &self.nodes[i];
        let hidden = |s: Status| (s == Status::Passed && !sp) || (s == Status::Ignored && !si);
        if i != 0 && hidden(n.status) {
            return;
        }
        out.push((i, depth));
        if n.expanded {
            let mut children = n.children.clone();
            match self.sort {
                Sort::Run => {}
                Sort::Name => children.sort_by(|a, b| {
                    self.nodes[*a]
                        .label
                        .to_lowercase()
                        .cmp(&self.nodes[*b].label.to_lowercase())
                }),
                // Slowest first; a group by its tests' time.
                Sort::Duration => children.sort_by(|a, b| {
                    self.time_of(*b)
                        .partial_cmp(&self.time_of(*a))
                        .unwrap_or(std::cmp::Ordering::Equal)
                }),
            }
            for c in children {
                self.walk(c, depth + 1, sp, si, out);
            }
        }
    }

    /// A node's time: a test's own, a group's tests' together.
    pub fn time_of(&self, i: usize) -> f64 {
        let n = &self.nodes[i];
        if n.test {
            n.secs.unwrap_or(0.0)
        } else {
            n.children.iter().map(|c| self.time_of(*c)).sum()
        }
    }

    /// The test that's running, if one is (Track Running Test, S19).
    pub fn running_test(&self) -> Option<usize> {
        self.nodes
            .iter()
            .rposition(|n| n.test && n.status == Status::Running)
    }

    /// The first failed test in the rows' order (S19).
    pub fn first_failed(&self, rows: &[(usize, usize)]) -> Option<usize> {
        rows.iter()
            .map(|r| r.0)
            .find(|&i| self.nodes[i].test && self.nodes[i].status == Status::Failed)
    }

    pub fn set_all_expanded(&mut self, open: bool) {
        self.changes += 1;
        for (i, n) in self.nodes.iter_mut().enumerate() {
            if !n.test {
                n.expanded = open || i == 0;
            }
        }
    }
}

/// A time as IntelliJ writes it: "5 ms", "1 s 250 ms".
pub fn duration(secs: f64) -> String {
    let ms = (secs * 1000.0).round() as u64;
    if ms < 1000 {
        format!("{ms} ms")
    } else {
        format!("{} s {} ms", ms / 1000, ms % 1000)
    }
}

// ── The tree widget ─────────────────────────────────────────────────────

const ROW: f32 = 22.0;

/// What the tree asks of its run.
#[derive(Clone, Debug, PartialEq)]
pub enum TreeAsk {
    Select(usize),
    Toggle(usize),
    /// Go to the test's source (double-click, Enter).
    Open(usize),
    /// A right-click: the node and where (window px).
    Menu(usize, (f32, f32)),
    /// View Difference (⌘D, D-623): a failed equality's two sides.
    Diff(usize),
}

pub struct TestTreeView {
    pub tree: Rc<RefCell<TestTree>>,
    pub rows: Vec<(usize, usize)>,
    pub selected: usize,
    pub asks: Rc<RefCell<Vec<TreeAsk>>>,
    /// The spinner's step, while something runs.
    epoch: Instant,
    /// Show Inline Statistics and Navigate with Single Click (S19).
    pub stats: bool,
    pub single_click: bool,
    shaped: HashMap<(usize, String), (f32, ShapedLine)>,
}

impl TestTreeView {
    /// Forget the shaped rows (their look changed).
    pub fn shaped_clear(&mut self) {
        self.shaped.clear();
    }

    pub fn new(tree: Rc<RefCell<TestTree>>, asks: Rc<RefCell<Vec<TreeAsk>>>) -> Self {
        Self {
            tree,
            rows: vec![(0, 0)],
            selected: 0,
            asks,
            epoch: Instant::now(),
            stats: true,
            single_click: false,
            shaped: HashMap::new(),
        }
    }

    fn row_at(&self, cx: &EventCx, y: f32) -> Option<usize> {
        let i = ((y - cx.bounds().y) / ROW).floor();
        (i >= 0.0 && (i as usize) < self.rows.len()).then_some(i as usize)
    }
}

impl Widget for TestTreeView {
    /// The selected row, for the scroll view it's laid out in to follow
    /// the keys (D-1141).
    fn selection_rect(&self) -> Option<oxide_render::Rect> {
        (!self.rows.is_empty())
            .then(|| oxide_render::Rect::new(0.0, self.selected as f32 * ROW, 1.0, ROW))
    }

    /// Shaped in the old theme's colours (D-339).
    fn theme_changed(&mut self) {
        self.shaped.clear();
    }

    fn style(&self) -> Style {
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    /// The widest row's width, so the tree scrolls sideways (D-187).
    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let tree = self.tree.borrow();
        let widest = self
            .rows
            .iter()
            .map(|&(i, depth)| {
                let n = &tree.nodes[i];
                let time = if self.stats {
                    n.secs.map(duration).unwrap_or_default()
                } else {
                    String::new()
                };
                let text = format!("{}  {time}", n.label);
                let w = cx
                    .text
                    .shape_line(&text, &[], theme::UI_TEXT.get(), &ui_style(13.0), cx.scale)
                    .width
                    / cx.scale;
                6.0 + depth as f32 * 16.0 + 16.0 + 22.0 + w
            })
            .fold(0.0, f32::max);
        (widest + 10.0, self.rows.len().max(1) as f32 * ROW)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let focused = cx.is_focused();
        let tree = self.tree.borrow();
        let mut spinning = false;
        for (r, &(i, depth)) in self.rows.iter().enumerate() {
            let n = &tree.nodes[i];
            let y = b.y + r as f32 * ROW;
            if r == self.selected {
                let c = if focused {
                    theme::SELECTION
                } else {
                    oxide_ui::theme::FILL
                };
                cx.scene.quad(
                    Quad::fill(Rect::new(b.x + 4.0, y + 1.0, b.w - 8.0, ROW - 2.0), c.get())
                        .rounded(4.0),
                );
            }
            let mut x = b.x + 6.0 + depth as f32 * 16.0;
            if !n.test && !n.children.is_empty() {
                let chevron = if n.expanded {
                    oxide_ui::icons::chevron_down()
                } else {
                    oxide_ui::icons::chevron_right()
                };
                cx.text
                    .paint_icon(cx.scene, chevron, (x, y + (ROW - 16.0) / 2.0), 16.0, 0.8);
            }
            x += 16.0;
            match n.status.icon() {
                Some(icon) => {
                    cx.text
                        .paint_icon(cx.scene, icon, (x, y + (ROW - 16.0) / 2.0), 16.0, 1.0);
                }
                None => {
                    // Running: IntelliJ's spinner, eight dots stepping.
                    spinning = true;
                    let step = (self.epoch.elapsed().as_millis() / 100) as usize % 8;
                    let (cx0, cy0) = (x + 8.0, y + ROW / 2.0);
                    for k in 0..8 {
                        let a = k as f32 / 8.0 * std::f32::consts::TAU;
                        let fade = ((k + 8 - step) % 8) as f32 / 8.0;
                        let c = theme::UI_TEXT_LABEL.with_alpha(0.25 + 0.75 * (1.0 - fade));
                        let (px, py) = (cx0 + a.sin() * 5.0, cy0 - a.cos() * 5.0);
                        cx.scene.quad(
                            Quad::fill(Rect::new(px - 1.25, py - 1.25, 2.5, 2.5), c).rounded(1.25),
                        );
                    }
                }
            }
            x += 22.0;
            let label = n.label.clone();
            let time = if self.stats {
                n.secs.map(duration).unwrap_or_default()
            } else {
                String::new()
            };
            let key = (i, format!("{label}\u{0}{time}"));
            let line = match self.shaped.get(&key) {
                Some((sc, l)) if *sc == s => l.clone(),
                _ => {
                    let text = if time.is_empty() {
                        label.clone()
                    } else {
                        format!("{label}  {time}")
                    };
                    let l = cx.text.shape_line_styled(
                        &text,
                        &[(
                            label.len()..text.len(),
                            oxide_render::SpanStyle {
                                color: theme::TEXT_MUTED.get(),
                                ..Default::default()
                            },
                        )],
                        theme::UI_TEXT.get(),
                        &ui_style(13.0),
                        s,
                    );
                    self.shaped.insert(key, (s, l.clone()));
                    l
                }
            };
            cx.scene.push_clip(Rect::new(b.x, y, b.w - 4.0, ROW));
            cx.text
                .paint_line(cx.scene, &line, (x, y + (ROW - line.height / s) / 2.0));
            cx.scene.pop_clip();
        }
        if spinning {
            // The next step, then again (a timed redraw, not polling).
            let at = Instant::now() + std::time::Duration::from_millis(100);
            cx.set_needs_display_at(at);
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown {
                pos,
                button,
                click_count,
            } => {
                let me = cx.id();
                cx.focus(me);
                if let Some(r) = self.row_at(cx, pos.1) {
                    self.selected = r;
                    let i = self.rows[r].0;
                    let depth = self.rows[r].1;
                    let chevron_end = cx.bounds().x + 6.0 + depth as f32 * 16.0 + 16.0;
                    let mut a = self.asks.borrow_mut();
                    a.push(TreeAsk::Select(i));
                    if *button == MouseButton::Right {
                        a.push(TreeAsk::Menu(i, *pos));
                    } else if pos.0 < chevron_end {
                        a.push(TreeAsk::Toggle(i));
                    } else if *click_count == 2 || self.single_click {
                        a.push(TreeAsk::Open(i));
                    }
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            Event::FocusGained | Event::FocusLost => {
                cx.set_needs_display();
                false
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let n = self.rows.len();
        if n == 0 {
            return false;
        }
        let i = self.rows[self.selected.min(n - 1)].0;
        let ask = if *action == actions::MOVE_DOWN {
            self.selected = (self.selected + 1).min(n - 1);
            TreeAsk::Select(self.rows[self.selected].0)
        } else if *action == actions::MOVE_UP {
            self.selected = self.selected.saturating_sub(1);
            TreeAsk::Select(self.rows[self.selected].0)
        } else if *action == actions::MOVE_RIGHT || *action == actions::MOVE_LEFT {
            let open = self.tree.borrow().nodes[i].expanded;
            if (*action == actions::MOVE_RIGHT) == open {
                return true;
            }
            TreeAsk::Toggle(i)
        } else if *action == actions::INSERT_NEWLINE {
            TreeAsk::Open(i)
        } else if *action == actions::DUPLICATE_LINE {
            // ⌘D, IntelliJ's View Difference in a test tree (D-623).
            TreeAsk::Diff(i)
        } else {
            return false;
        };
        self.asks.borrow_mut().push(ask);
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::MOVE_LEFT,
            actions::MOVE_RIGHT,
            actions::INSERT_NEWLINE,
        ]
        .contains(action)
            || (*action == actions::DUPLICATE_LINE
                && self.rows.get(self.selected).is_some_and(|r| {
                    self.tree.borrow().nodes[r.0]
                        .failure
                        .as_ref()
                        .is_some_and(|f| f.compare.is_some())
                }))
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Tree);
        cx.node.set_label(self.tree.borrow().summary());
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passed(name: &str, secs: f64) -> TestEvent {
        TestEvent::Passed {
            name: name.into(),
            secs: Some(secs),
            output: String::new(),
        }
    }

    /// Sorting (S19): as run, by name, slowest first (a group by its
    /// tests' time); the running test and the first failed one found.
    #[test]
    fn rows_sort_and_running_and_failed_tests_are_found() {
        let mut t = TestTree::default();
        t.event(passed("b::slow", 2.0));
        t.event(passed("a::quick", 0.1));
        t.event(passed("a::slower", 0.5));
        t.event(TestEvent::Failed {
            name: "a::broken".into(),
            secs: Some(0.2),
            output: String::new(),
        });
        t.event(TestEvent::Started("c::going".into()));
        let labels = |t: &TestTree| -> Vec<String> {
            t.rows(true, true)
                .iter()
                .skip(1)
                .map(|&(i, _)| t.nodes[i].label.clone())
                .collect()
        };
        assert_eq!(
            labels(&t),
            ["b", "slow", "a", "quick", "slower", "broken", "c", "going"]
        );
        t.sort = Sort::Name;
        assert_eq!(
            labels(&t),
            ["a", "broken", "quick", "slower", "b", "slow", "c", "going"]
        );
        t.sort = Sort::Duration;
        assert_eq!(
            labels(&t),
            ["b", "slow", "a", "slower", "broken", "quick", "c", "going"]
        );
        assert_eq!(t.nodes[t.running_test().unwrap()].label, "going");
        let rows = t.rows(true, true);
        assert_eq!(t.nodes[t.first_failed(&rows).unwrap()].label, "broken");
        assert_eq!(Sort::from_key(Sort::Duration.key()), Sort::Duration);
    }

    #[test]
    fn a_run_builds_the_tree_rolls_statuses_up_and_sums_it_up() {
        let mut t = TestTree::default();
        t.event(TestEvent::SuiteStarted(4));
        t.event(TestEvent::Started("models::tests::adds".into()));
        assert_eq!(t.summary(), "Running tests… 0 of 4");
        t.event(passed("models::tests::adds", 0.002));
        t.event(TestEvent::Failed {
            name: "models::tests::bad".into(),
            secs: Some(0.003),
            output: "panicked at src/models.rs:9:5".into(),
        });
        t.event(TestEvent::Ignored("routes::slow".into()));
        t.event(TestEvent::Started("routes::hangs".into()));
        let labels: Vec<String> = t
            .rows(true, true)
            .iter()
            .map(|&(i, d)| format!("{d}:{}:{:?}", t.nodes[i].label, t.nodes[i].status))
            .collect();
        assert_eq!(
            labels,
            [
                "0:Test Results:Failed",
                "1:models:Failed",
                "2:tests:Failed",
                "3:adds:Passed",
                "3:bad:Failed",
                "1:routes:Running",
                "2:slow:Ignored",
                "2:hangs:Running",
            ]
        );
        assert_eq!(t.failed(), ["models::tests::bad"]);
        t.finish();
        assert_eq!(
            t.nodes[t.by_name["routes::hangs"]].status,
            Status::Terminated,
            "unfinished when the run ended"
        );
        assert_eq!(t.summary(), "Tests failed: 1, passed: 1 of 4 tests – 5 ms");
        // Passed and ignored tests hidden: only the way to the failure.
        let shown: Vec<&str> = t
            .rows(false, false)
            .iter()
            .map(|&(i, _)| t.nodes[i].label.as_str())
            .collect();
        assert_eq!(
            shown,
            ["Test Results", "models", "tests", "bad", "routes", "hangs"]
        );
        t.set_all_expanded(false);
        assert_eq!(t.rows(true, true).len(), 3, "the root and its two groups");
    }

    #[test]
    fn all_passing_reads_as_intellij_does() {
        let mut t = TestTree::default();
        t.event(TestEvent::SuiteStarted(1));
        t.event(passed("a::b", 1.25));
        t.finish();
        assert_eq!(t.summary(), "Tests passed: 1 of 1 test – 1 s 250 ms");
        assert_eq!(duration(0.0004), "0 ms");
        // A tool that quits before any test (D-626: nextest missing).
        let mut t = TestTree::default();
        t.finish_with(Some(101));
        assert_eq!(t.summary(), "Test framework quit unexpectedly");
        assert_eq!(t.nodes[0].status, Status::Terminated);
        let mut t = TestTree::default();
        t.finish_with(Some(0));
        assert_eq!(t.summary(), "No tests were run");
    }

    /// A tool's own levels keep the test's full name (D-624); a failure
    /// stays on its test until it passes (D-622).
    #[test]
    fn levels_and_failures() {
        let mut t = TestTree {
            split: Some(Box::new(|n: &str| {
                n.split(" - ").map(str::to_string).collect()
            })),
            ..Default::default()
        };
        let name = "src/lib.rs - a::b (line 3)";
        t.event(TestEvent::Failed {
            name: name.into(),
            secs: None,
            output: String::new(),
        });
        let labels: Vec<&str> = t.nodes.iter().map(|n| n.label.as_str()).collect();
        assert_eq!(labels, ["Test Results", "src/lib.rs", "a::b (line 3)"]);
        assert_eq!(t.failed(), [name]);
        let f = Failure {
            at: Some(("src/lib.rs".into(), 4, 5)),
            message: "boom".into(),
            compare: Some(("1".into(), "2".into())),
            ..Default::default()
        };
        t.set_failure(name, f.clone(), Some(("/p/src/lib.rs".into(), 3, 4)), None);
        assert_eq!(t.nodes[2].failure, Some(f));
        t.event(passed(name, 0.1));
        assert_eq!(
            (t.nodes[2].failure.clone(), t.nodes[2].location.clone()),
            (None, None)
        );
    }
}
