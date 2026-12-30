//! The debugger (ADR 0009, D-167): breakpoints, a debug session over the
//! language's debug adapter, and the Debug tool window (⌘5).
//!
//! - **Breakpoints** belong to files and lines (the editor moves them with
//!   edits); a click on a line number toggles one.
//! - **A session** first builds what the profile's plan says (its standard
//!   error shown in the Console), works out the launch on the same worker
//!   thread, then starts the adapter (`oxide-dap`, out of process) and
//!   drives it: `initialize`, `launch`, every file's breakpoints,
//!   `configurationDone`; on `stopped`, the stack, then the top frame's
//!   scopes and variables; `output` into the Console; `exited` ends it.
//! - **The Debug window**: Resume, Pause, Stop and the steps above; the
//!   stack (Frames) beside the variables (an expandable tree); the
//!   program's output under Console.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};

use oxide_dap::protocol::{self, SourceBreakpoint, StackFrame, Variable};
use oxide_dap::{DapClient, DapEvent};
use oxide_editor::{BreakpointKind, BreakpointMark, EditorView};
use oxide_render::{Icon, Quad, Rect, SpanStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{
    Button, IconBar, Label, Panel, PopUpButton, Popup, TabBar, TabItem, TextField, scroll_view,
    ui_style,
};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;
use serde_json::{Value, json};

use crate::profile::{DebugPlan, RunConfig};
use crate::{Anchor, ToolWindow};

/// Wakes the UI thread when a session has news: the workbench's
/// [`oxide_ui::Waker`], or a test's own.
#[derive(Clone)]
pub struct Waker(std::sync::Arc<dyn Fn() + Send + Sync>);

impl Waker {
    pub fn new(f: impl Fn() + Send + Sync + 'static) -> Self {
        Self(std::sync::Arc::new(f))
    }

    pub fn wake(&self) {
        (self.0)()
    }
}

impl From<&oxide_ui::Waker> for Waker {
    fn from(w: &oxide_ui::Waker) -> Self {
        let w = w.clone();
        Self::new(move || w.wake())
    }
}

/// A launch's `env` with the project's variables under its own (D-751):
/// as the launch gives them, an object of names (debugpy's) or a list of
/// `NAME=value` (lldb-dap's, and what's made when it has none).
pub fn with_env(project: &[(String, String)], env: &Value) -> Value {
    match env {
        Value::Object(own) => {
            let mut m = serde_json::Map::new();
            for (k, v) in project {
                m.insert(k.clone(), json!(v));
            }
            m.extend(own.clone());
            Value::Object(m)
        }
        _ => {
            let own: Vec<String> = env
                .as_array()
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(str::to_string))
                        .collect()
                })
                .unwrap_or_default();
            let named = |l: &String| l.split('=').next().unwrap_or("").to_string();
            let mine: Vec<String> = own.iter().map(named).collect();
            let mut out: Vec<String> = project
                .iter()
                .filter(|(k, _)| !mine.contains(k))
                .map(|(k, v)| format!("{k}={v}"))
                .collect();
            out.extend(own);
            json!(out)
        }
    }
}

/// The Debugger settings page and its settings (S19).
pub const SETTINGS_PAGE: &str = "Build, Execution, Deployment/Debugger";
pub const SHOW_ON_BREAKPOINT: &str = "debugger.show_on_breakpoint";
pub const FOCUS_ON_BREAKPOINT: &str = "debugger.focus_on_breakpoint";
pub const HIDE_ON_END: &str = "debugger.hide_on_end";
pub const CENTER_EXECUTION_POINT: &str = "debugger.center_execution_point";
pub const CLICK_RUNS_TO_CURSOR: &str = "debugger.click_runs_to_cursor";
pub const REMOVE_BREAKPOINT: &str = "debugger.remove_breakpoint";
pub const HEX: &str = "debugger.hex";
pub const HOVER_VALUES: &str = "debugger.hover_values";
/// What the debugger console shows (S25): `all`, `warnings` (and errors)
/// or `errors`.
pub const CONSOLE_SHOWS: &str = "debugger.console_shows";
/// The Debug window's layout (S22).
pub const SEPARATE_WATCHES: &str = "debugger.layout.separate_watches";
pub const HIDE_FRAMES: &str = "debugger.layout.hide_frames";
pub const HIDDEN_VIEWS: &str = "debugger.layout.hidden_views";
pub const HIDDEN_TOOLS: &str = "debugger.layout.hidden_tools";
pub const VIEW_ORDER: &str = "debugger.layout.view_order";

impl Layout {
    pub fn from_settings(s: &crate::settings::Settings) -> Self {
        let list = |k: &str| crate::settings::list_items(&s.get(k));
        Self {
            view_order: list(VIEW_ORDER),
            hidden_views: list(HIDDEN_VIEWS),
            hide_frames: s.bool(HIDE_FRAMES),
            separate_watches: s.bool(SEPARATE_WATCHES),
            hidden_tools: list(HIDDEN_TOOLS),
        }
    }

    /// As settings, to keep (key, value).
    pub fn to_settings(&self) -> Vec<(&'static str, serde_json::Value)> {
        vec![
            (SEPARATE_WATCHES, serde_json::json!(self.separate_watches)),
            (HIDE_FRAMES, serde_json::json!(self.hide_frames)),
            (HIDDEN_VIEWS, serde_json::json!(self.hidden_views)),
            (VIEW_ORDER, serde_json::json!(self.view_order)),
            (HIDDEN_TOOLS, serde_json::json!(self.hidden_tools)),
        ]
    }
}

/// An inline watch (S22).
#[derive(Clone, Debug, PartialEq)]
pub struct InlineWatch {
    pub path: PathBuf,
    pub line: usize,
    pub expr: String,
}

/// The Debug window's layout (S22, IntelliJ's Layout Settings and its
/// toolbar's customisation): views and toolbar buttons left out (by
/// title), the frames hidden, and the watches in a tab of their own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// The views' order, by title, where they've been dragged.
    pub view_order: Vec<String>,
    pub hidden_views: Vec<String>,
    pub hide_frames: bool,
    pub separate_watches: bool,
    pub hidden_tools: Vec<String>,
}

/// The Debugger page's settings, as the debugger uses them (S19).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    pub show_on_breakpoint: bool,
    pub focus_on_breakpoint: bool,
    pub hide_on_end: bool,
    pub center: bool,
    pub click_runs_to_cursor: bool,
    /// Breakpoints are removed by the middle button; a left click turns
    /// them on and off.
    pub remove_by_middle: bool,
    pub hex: bool,
    /// Show value tooltip on mouse hover.
    pub hover_values: bool,
    /// The console's least severity shown (S25): 0 all, 1 warnings and
    /// errors, 2 errors.
    pub console_level: u8,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            show_on_breakpoint: true,
            focus_on_breakpoint: false,
            hide_on_end: false,
            center: false,
            click_runs_to_cursor: false,
            remove_by_middle: false,
            hex: false,
            hover_values: true,
            console_level: 0,
        }
    }
}

impl Prefs {
    pub fn from_settings(s: &crate::settings::Settings) -> Self {
        Self {
            show_on_breakpoint: s.bool(SHOW_ON_BREAKPOINT),
            focus_on_breakpoint: s.bool(FOCUS_ON_BREAKPOINT),
            hide_on_end: s.bool(HIDE_ON_END),
            center: s.bool(CENTER_EXECUTION_POINT),
            click_runs_to_cursor: s.bool(CLICK_RUNS_TO_CURSOR),
            remove_by_middle: s.text(REMOVE_BREAKPOINT) == "middle",
            hex: s.bool(HEX),
            hover_values: s.bool(HOVER_VALUES),
            console_level: match s.text(CONSOLE_SHOWS).as_str() {
                "errors" => 2,
                "warnings" => 1,
                _ => 0,
            },
        }
    }
}

/// Run ▸ Debug: the last configuration again under the debugger (⌃D).
pub const DEBUG: Action = Action::new("debug.debug");
/// Run ▸ Debug Context Configuration: the ▶ at or above the caret (⌃⇧D).
pub const DEBUG_CONTEXT: Action = Action::new("debug.debugContext");
/// Run ▸ Resume Program (⌥⌘R), Pause Program.
pub const RESUME: Action = Action::new("debug.resume");
pub const PAUSE: Action = Action::new("debug.pause");
/// Run ▸ Step Over (F8), Step Into (F7), Step Out (⇧F8).
pub const STEP_OVER: Action = Action::new("debug.stepOver");
pub const STEP_INTO: Action = Action::new("debug.stepInto");
pub const STEP_OUT: Action = Action::new("debug.stepOut");
/// Force Step Over (⌥⇧F8), Force Step Into (⌥⇧F7) and Force Run to Cursor
/// (⌥⌘F9) (S19, IntelliJ's): past breakpoints, and into skipped code.
pub const FORCE_STEP_OVER: Action = Action::new("debug.forceStepOver");
pub const FORCE_STEP_INTO: Action = Action::new("debug.forceStepInto");
pub const FORCE_RUN_TO_CURSOR: Action = Action::new("debug.forceRunToCursor");
/// Set Execution Point to Cursor (S22): the stopped thread goes on from
/// the caret's line, the code between not run (DAP's `goto`).
pub const SET_EXECUTION_POINT: Action = Action::new("debug.setExecutionPoint");
/// Quick Evaluate Expression (⌥⌘F8, S19): the selection's or the caret's
/// expression's value in a popup.
pub const QUICK_EVALUATE: Action = Action::new("debug.quickEvaluate");
/// Copy Stack (S19): the Frames' stack as text.
pub const COPY_STACK: Action = Action::new("debug.copyStack");
/// View as Hex (S19): values in hexadecimal, or not.
pub const VIEW_AS_HEX: Action = Action::new("debug.viewAsHex");
/// Run ▸ Toggle Line Breakpoint (⌘F8).
pub const TOGGLE_BREAKPOINT: Action = Action::new("debug.toggleBreakpoint");
/// Run ▸ Evaluate Expression… (⌥F8), Run to Cursor (⌥F9), View
/// Breakpoints… (⇧⌘F8) (D-179, D-180).
pub const EVALUATE: Action = Action::new("debug.evaluate");
/// Evaluate a code fragment (S22): ⌘Enter in Evaluate's code fragment
/// mode, where Enter makes a new line.
pub const EVALUATE_FRAGMENT: Action = Action::new("debug.evaluateFragment");
/// Add Inline Watch and Remove Inline Watch (S22, IntelliJ's): an
/// expression shown at the caret's line while stopped.
pub const ADD_INLINE_WATCH: Action = Action::new("debug.addInlineWatch");
pub const REMOVE_INLINE_WATCH: Action = Action::new("debug.removeInlineWatch");
pub const RUN_TO_CURSOR: Action = Action::new("debug.runToCursor");
pub const VIEW_BREAKPOINTS: Action = Action::new("debug.viewBreakpoints");
/// Reload Changed Classes (hot swap, D-480): rebuild, then the program
/// takes the changed code while it runs.
pub const RELOAD_CLASSES: Action = Action::new("debug.reloadClasses");
/// IntelliJ's Set Value (F2 in the Variables tree, D-476).
pub const SET_VALUE: Action = Action::new("debug.setValue");
/// Run ▸ Show Execution Point (⌥F10) and Mute Breakpoints (S14).
pub const SHOW_EXECUTION_POINT: Action = Action::new("debug.showExecutionPoint");
pub const MUTE_BREAKPOINTS: Action = Action::new("debug.muteBreakpoints");
/// A Variables row's Jump to Source (F4, ⌘↓) and Jump to Type Source
/// (⇧F4), IntelliJ's `XDebugger.JumpToSource` and `JumpToTypeSource`.
pub const JUMP_TO_SOURCE: Action = Action::new("debug.jumpToSource");
pub const JUMP_TO_TYPE_SOURCE: Action = Action::new("debug.jumpToTypeSource");
/// The editor's Add to Watches and Evaluate in Console while stopped (the
/// selection, else the expression at the caret; S14).
pub const ADD_TO_WATCHES: Action = Action::new("debug.addToWatches");
pub const EVALUATE_IN_CONSOLE: Action = Action::new("debug.evaluateInConsole");
/// Show Disassembly (S14): the selected frame's code as instructions, in an
/// editor tab (CLion's and RustRover's Disassembly view).
pub const SHOW_DISASSEMBLY: Action = Action::new("debug.showDisassembly");
/// Run ▸ Attach to Process… (⌥⇧F5, S14).
pub const ATTACH_TO_PROCESS: Action = Action::new("debug.attachToProcess");
/// Attach to an Unstarted Process (S22): a name or path asked, the
/// debugger waiting for it to start.
pub const ATTACH_UNSTARTED: Action = Action::new("debug.attachUnstarted");

/// The Variables tree's menu (IntelliJ's `XDebugger.ValueGroup`, and
/// `XDebugger.Watches.Tree.Popup`'s watch rows above it), by row id.
pub(crate) const ROW_INSPECT: usize = 0;
pub(crate) const ROW_SET_VALUE: usize = 1;
pub(crate) const ROW_COPY_VALUE: usize = 2;
pub(crate) const ROW_COMPARE: usize = 3;
pub(crate) const ROW_COPY_NAME: usize = 4;
pub(crate) const ROW_EVALUATE: usize = 5;
pub(crate) const ROW_ADD_WATCH: usize = 6;
pub(crate) const ROW_JUMP_SOURCE: usize = 7;
pub(crate) const ROW_JUMP_TYPE: usize = 8;
pub(crate) const ROW_NEW_WATCH: usize = 9;
pub(crate) const ROW_REMOVE_WATCH: usize = 10;
pub(crate) const ROW_REMOVE_ALL_WATCHES: usize = 11;
pub(crate) const ROW_EDIT_WATCH: usize = 12;
pub(crate) const ROW_EVALUATE_IN_CONSOLE: usize = 13;
pub(crate) const ROW_SHOW_IN_MEMORY: usize = 14;
pub(crate) const ROW_DUPLICATE_WATCH: usize = 15;
pub(crate) const ROW_VIEW_HEX: usize = 16;

/// How Set Value's editor ended: `Some(Some(text))` on Enter,
/// `Some(None)` on Escape, `None` while it's open.
type EditOutcome = Rc<RefCell<Option<Option<String>>>>;

/// The reference of the variables row `i` is in (D-476): the row above it
/// one level out, or for a top-level row the locals scope's.
fn parent_ref(rows: &[VarRow], i: usize, locals: i64) -> i64 {
    let Some(row) = rows.get(i) else { return 0 };
    if row.depth == 0 {
        return locals;
    }
    rows[..i]
        .iter()
        .rev()
        .find(|r| r.depth + 1 == row.depth)
        .map_or(0, |r| r.var.variables_reference)
}

// ── Breakpoints ─────────────────────────────────────────────────────────

#[derive(Clone, Debug, PartialEq)]
pub struct Breakpoint {
    pub id: u64,
    pub path: PathBuf,
    /// 0-based.
    pub line: usize,
    pub condition: Option<String>,
    pub hit: Option<String>,
    pub log: Option<String>,
    pub enabled: bool,
    /// What the adapter said: placed in code or not (`None`: not asked).
    pub verified: Option<bool>,
    /// Run to Cursor's: unseen, gone at the next stop (D-179).
    pub temporary: bool,
    /// IntelliJ's Suspend (S19): off, the program only logs what's
    /// asked and runs on.
    pub suspend: bool,
    /// Log "Breakpoint reached at …" (S19).
    pub log_hit: bool,
    /// Log the stack trace (S19).
    pub log_stack: bool,
    /// Removed once hit (S19).
    pub remove_once_hit: bool,
    /// Disabled until this breakpoint is hit, in each session (S19).
    pub after: Option<u64>,
    /// Placed by its file's name, not its path (S19): code built
    /// elsewhere (another checkout, a container) still stops.
    pub file_name_only: bool,
    /// What it's for (S22, IntelliJ's breakpoint description), and the
    /// group it's listed in (empty: by its file).
    pub description: String,
    pub group: String,
}

impl Breakpoint {
    /// A plain breakpoint: enabled, stopping.
    pub fn new(id: u64, path: &Path, line: usize) -> Self {
        Self {
            id,
            path: path.to_path_buf(),
            line,
            condition: None,
            hit: None,
            log: None,
            enabled: true,
            verified: None,
            temporary: false,
            suspend: true,
            log_hit: false,
            log_stack: false,
            remove_once_hit: false,
            after: None,
            file_name_only: false,
            description: String::new(),
            group: String::new(),
        }
    }

    /// Where it is, as the console says it: `file.rs:12`.
    pub fn place(&self) -> String {
        let name = self
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        format!("{name}:{}", self.line + 1)
    }

    fn kind(&self) -> BreakpointKind {
        if !self.enabled {
            BreakpointKind::Disabled
        } else if self.verified == Some(false) {
            BreakpointKind::Unverified
        } else if self.log.is_some() || !self.suspend {
            BreakpointKind::Log
        } else if self.condition.is_some() || self.hit.is_some() {
            BreakpointKind::Conditional
        } else {
            BreakpointKind::Line
        }
    }
}

/// An adapter's exception breakpoint, on or off (D-476).
#[derive(Clone, Debug, PartialEq)]
pub struct ExceptionBreakpoint {
    /// The adapter's `adapterID`.
    pub adapter: &'static str,
    pub filter: &'static str,
    pub label: &'static str,
    pub enabled: bool,
    /// A function breakpoint standing for it (D-613: `rust_panic`).
    pub function: Option<&'static str>,
    /// The setting that turns it on (D-635): not a row in View
    /// Breakpoints, and not saved with them.
    pub setting: Option<&'static str>,
}

impl ExceptionBreakpoint {
    fn key(&self) -> String {
        format!("{}/{}", self.adapter, self.filter)
    }
}

#[derive(Default)]
pub struct Breakpoints {
    pub list: Vec<Breakpoint>,
    next: u64,
    /// The adapters' exception breakpoints (D-476).
    pub exceptions: Vec<ExceptionBreakpoint>,
    /// Their saved states, by `adapter/filter` (kept for adapters not
    /// contributed now).
    saved_exceptions: std::collections::BTreeMap<String, bool>,
    /// Files whose breakpoints were sent by name (S19), so a set by name
    /// is sent (if empty) to clear them.
    named: RefCell<std::collections::HashSet<PathBuf>>,
    /// Files of breakpoints that stopped waiting for a removed one (S19),
    /// to send again.
    pub waiting_freed: Vec<PathBuf>,
}

/// What the IDE does when a breakpoint that needs it stops (S19).
#[derive(Clone, Debug, PartialEq)]
pub struct StopRule {
    pub id: u64,
    pub suspend: bool,
    /// "Breakpoint reached at …", when asked.
    pub hit_line: Option<String>,
    /// The log message (`{expr}` evaluated).
    pub message: Option<String>,
    pub stack: bool,
    pub remove: bool,
    pub after: Option<u64>,
}

impl Breakpoints {
    /// The exception breakpoints the adapters offer, each on or off as
    /// saved, else as the adapter says.
    pub fn set_exception_filters(&mut self, adapters: &[crate::language::DebugAdapter]) {
        self.exceptions = adapters
            .iter()
            .flat_map(|a| {
                a.exception_filters.iter().map(|f| ExceptionBreakpoint {
                    adapter: a.adapter_id,
                    filter: f.id,
                    label: f.label,
                    enabled: f.default,
                    function: f.function,
                    setting: f.setting,
                })
            })
            .collect();
        self.apply_saved_exceptions();
    }

    fn apply_saved_exceptions(&mut self) {
        for e in &mut self.exceptions {
            if e.setting.is_none()
                && let Some(on) = self.saved_exceptions.get(&e.key())
            {
                e.enabled = *on;
            }
        }
    }

    /// Turn an exception breakpoint on or off.
    pub fn set_exception(&mut self, index: usize, on: bool) {
        if let Some(e) = self.exceptions.get_mut(index) {
            e.enabled = on;
            self.saved_exceptions.insert(e.key(), on);
        }
    }

    /// Those of them a setting turns on and off (D-635), as `settings`
    /// say. Returns whether any changed (to send them again).
    pub fn apply_settings(&mut self, settings: &crate::settings::Settings) -> bool {
        let mut changed = false;
        for e in &mut self.exceptions {
            if let Some(key) = e.setting {
                let on = settings.bool(key);
                changed |= e.enabled != on;
                e.enabled = on;
            }
        }
        changed
    }

    /// The filters on for `adapter`, for `setExceptionBreakpoints`.
    pub fn exception_filters(&self, adapter: &str) -> Vec<String> {
        self.exceptions
            .iter()
            .filter(|e| e.adapter == adapter && e.enabled && e.function.is_none())
            .map(|e| e.filter.to_string())
            .collect()
    }

    /// The functions to stop in for `adapter` (D-613), for
    /// `setFunctionBreakpoints`: those of its exception breakpoints that
    /// are on and stand for a function.
    pub fn function_breakpoints(&self, adapter: &str) -> Vec<String> {
        self.exceptions
            .iter()
            .filter(|e| e.adapter == adapter && e.enabled)
            .filter_map(|e| e.function.map(str::to_string))
            .collect()
    }

    /// `setFunctionBreakpoints`' arguments for these functions.
    pub fn function_breakpoints_args(names: &[String]) -> Value {
        json!({ "breakpoints": names.iter().map(|n| json!({ "name": n })).collect::<Vec<_>>() })
    }

    /// For the workspace state.
    pub fn exceptions_json(&self) -> Value {
        let mut all = self.saved_exceptions.clone();
        for e in self.exceptions.iter().filter(|e| e.setting.is_none()) {
            all.insert(e.key(), e.enabled);
        }
        json!(all)
    }

    /// From the workspace state.
    pub fn load_exceptions(&mut self, v: &Value) {
        self.saved_exceptions = v
            .as_object()
            .into_iter()
            .flatten()
            .filter_map(|(k, v)| Some((k.clone(), v.as_bool()?)))
            .collect();
        self.apply_saved_exceptions();
    }

    /// Add one at `line` of `path`, or remove the one there. Returns
    /// whether it was added.
    pub fn toggle(&mut self, path: &Path, line: usize) -> bool {
        if let Some(i) = self
            .list
            .iter()
            .position(|b| b.path == path && b.line == line)
        {
            let gone = self.list.remove(i);
            // Those waiting for it don't any more (S19).
            for d in &mut self.list {
                if d.after == Some(gone.id) {
                    d.after = None;
                    self.waiting_freed.push(d.path.clone());
                }
            }
            return false;
        }
        self.add(path, line, false);
        true
    }

    /// A new breakpoint at `line` of `path`; its id.
    pub fn add(&mut self, path: &Path, line: usize, temporary: bool) -> u64 {
        self.next += 1;
        let mut b = Breakpoint::new(self.next, path, line);
        b.temporary = temporary;
        self.list.push(b);
        self.next
    }

    pub fn get_mut(&mut self, id: u64) -> Option<&mut Breakpoint> {
        self.list.iter_mut().find(|b| b.id == id)
    }

    /// The breakpoint at `from` dragged to `to` (S22): moved there, or a
    /// copy of it with all its settings. Not onto another one; whether it
    /// was done.
    pub fn move_to(&mut self, path: &Path, from: usize, to: usize, copy: bool) -> bool {
        if from == to || self.at(path, to).is_some() {
            return false;
        }
        let Some(i) = self
            .list
            .iter()
            .position(|b| b.path == path && b.line == from)
        else {
            return false;
        };
        if copy {
            self.next += 1;
            let mut b = self.list[i].clone();
            b.id = self.next;
            b.line = to;
            b.verified = None;
            self.list.push(b);
        } else {
            self.list[i].line = to;
            self.list[i].verified = None;
        }
        true
    }

    pub fn at(&self, path: &Path, line: usize) -> Option<&Breakpoint> {
        self.list
            .iter()
            .find(|b| b.path == path && b.line == line && !b.temporary)
    }

    /// Drop the temporary ones; the files they were in.
    pub fn drop_temporary(&mut self) -> Vec<PathBuf> {
        let files: Vec<PathBuf> = self
            .list
            .iter()
            .filter(|b| b.temporary)
            .map(|b| b.path.clone())
            .collect();
        self.list.retain(|b| !b.temporary);
        files
    }

    /// For the workspace state: paths relative to `root` when inside it.
    pub fn to_json(&self, root: &Path) -> Value {
        Value::Array(
            self.list
                .iter()
                .filter(|b| !b.temporary)
                .map(|b| {
                    let rel = |p: &Path| {
                        p.strip_prefix(root)
                            .unwrap_or(p)
                            .to_string_lossy()
                            .into_owned()
                    };
                    let mut v = json!({
                        "path": rel(&b.path),
                        "line": b.line,
                        "condition": b.condition,
                        "hit": b.hit,
                        "log": b.log,
                        "enabled": b.enabled,
                    });
                    // S19's (the others only when set).
                    v["suspend"] = json!(b.suspend);
                    for (k, on) in [
                        ("log_hit", b.log_hit),
                        ("log_stack", b.log_stack),
                        ("remove_once_hit", b.remove_once_hit),
                        ("file_name_only", b.file_name_only),
                    ] {
                        if on {
                            v[k] = json!(true);
                        }
                    }
                    // Its description and group (S22), when set.
                    for (k, t) in [("description", &b.description), ("group", &b.group)] {
                        if !t.is_empty() {
                            v[k] = json!(t);
                        }
                    }
                    // The one it waits for, by place (ids are made anew).
                    if let Some(m) = b.after.and_then(|m| self.list.iter().find(|x| x.id == m)) {
                        v["after"] = json!({ "path": rel(&m.path), "line": m.line });
                    }
                    v
                })
                .collect(),
        )
    }

    /// From the workspace state (replacing these).
    pub fn load(&mut self, v: &Value, root: &Path) {
        self.list.clear();
        let mut afters: Vec<(u64, PathBuf, usize)> = Vec::new();
        for b in v.as_array().into_iter().flatten() {
            let (Some(path), Some(line)) = (b["path"].as_str(), b["line"].as_u64()) else {
                continue;
            };
            let id = self.add(&root.join(path), line as usize, false);
            let text = |k: &str| b[k].as_str().map(str::to_string);
            if let Some(n) = self.get_mut(id) {
                n.condition = text("condition");
                n.hit = text("hit");
                n.log = text("log");
                n.enabled = b["enabled"].as_bool().unwrap_or(true);
                // Before S19 a message meant logging instead of stopping.
                n.suspend = b["suspend"].as_bool().unwrap_or(n.log.is_none());
                let on = |k: &str| b[k].as_bool().unwrap_or(false);
                n.log_hit = on("log_hit");
                n.log_stack = on("log_stack");
                n.remove_once_hit = on("remove_once_hit");
                n.file_name_only = on("file_name_only");
                n.description = text("description").unwrap_or_default();
                n.group = text("group").unwrap_or_default();
            }
            if let (Some(p), Some(l)) = (b["after"]["path"].as_str(), b["after"]["line"].as_u64()) {
                afters.push((id, root.join(p), l as usize));
            }
        }
        for (id, p, l) in afters {
            let m = self.at(&p, l).map(|m| m.id);
            if let Some(b) = self.get_mut(id) {
                b.after = m;
            }
        }
    }

    /// Whether `b` needs the IDE at its stops (S19): its stack logged,
    /// removed once hit, waiting for another, or one another waits for.
    fn ide_side(&self, b: &Breakpoint) -> bool {
        b.log_stack
            || b.remove_once_hit
            || b.after.is_some()
            // Logging and stopping both: the IDE logs, the adapter stops.
            || b.suspend && (b.log.is_some() || b.log_hit)
            || self
                .list
                .iter()
                .any(|d| d.enabled && d.after == Some(b.id))
    }

    /// What the IDE does at the stops of breakpoints that need it (S19).
    pub fn stop_rules(&self) -> Vec<StopRule> {
        self.list
            .iter()
            .filter(|b| b.enabled && self.ide_side(b))
            .map(|b| StopRule {
                id: b.id,
                suspend: b.suspend,
                hit_line: b
                    .log_hit
                    .then(|| format!("Breakpoint reached at {}", b.place())),
                message: b.log.clone(),
                stack: b.log_stack,
                remove: b.remove_once_hit,
                after: b.after,
            })
            .collect()
    }

    /// The editor's marks for `path`.
    pub fn marks(&self, path: &Path) -> Vec<BreakpointMark> {
        self.list
            .iter()
            .filter(|b| b.path == path && !b.temporary)
            .map(|b| BreakpointMark {
                id: b.id,
                line: b.line,
                kind: b.kind(),
            })
            .collect()
    }

    /// Follow the editor's marks (moved by edits). Returns whether any
    /// line changed.
    pub fn follow(&mut self, path: &Path, marks: &[BreakpointMark]) -> bool {
        let mut changed = false;
        for m in marks {
            if let Some(b) = self
                .list
                .iter_mut()
                .find(|b| b.id == m.id && b.path == path && b.line != m.line)
            {
                b.line = m.line;
                changed = true;
            }
        }
        changed
    }

    /// `path`'s breakpoints for the adapter (enabled ones; 1-based):
    /// those placed by path, or (`by_name`) by the file's name alone.
    fn source(&self, path: &Path, by_name: bool) -> (Vec<u64>, Vec<SourceBreakpoint>) {
        self.list
            .iter()
            .filter(|b| b.path == path && b.enabled && b.file_name_only == by_name)
            .filter_map(|b| {
                let log_message = if self.ide_side(b) {
                    // It stops; the IDE logs what's asked (S19).
                    None
                } else if b.suspend {
                    b.log.clone()
                } else {
                    // Not stopping (S19): the adapter logs it all.
                    let lines: Vec<String> = b
                        .log_hit
                        .then(|| format!("Breakpoint reached at {}", b.place()))
                        .into_iter()
                        .chain(b.log.clone())
                        .collect();
                    if lines.is_empty() {
                        // Nothing to log and not stopping: nothing to do.
                        return None;
                    }
                    Some(lines.join("\n"))
                };
                Some((
                    b.id,
                    SourceBreakpoint {
                        line: b.line as u32 + 1,
                        condition: b.condition.clone(),
                        hit_condition: b.hit.clone(),
                        log_message,
                    },
                ))
            })
            .unzip()
    }

    /// The sets the adapter gets for `path`: by its path, and by its
    /// name when any of its breakpoints is placed so (or was: an empty
    /// set clears them).
    fn sets_for(&self, path: &Path) -> Vec<(PathBuf, Vec<u64>, Vec<SourceBreakpoint>)> {
        let (ids, bps) = self.source(path, false);
        let mut out = vec![(path.to_path_buf(), ids, bps)];
        let named = self.list.iter().any(|b| b.path == path && b.file_name_only);
        if (named || self.named.borrow().contains(path))
            && let Some(name) = path.file_name()
        {
            let (ids, bps) = self.source(path, true);
            out.push((PathBuf::from(name), ids, bps));
            if named {
                self.named.borrow_mut().insert(path.to_path_buf());
            }
        }
        out
    }

    fn files(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self.list.iter().map(|b| b.path.clone()).collect();
        v.sort();
        v.dedup();
        v
    }
}

// ── A session ───────────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Building,
    Starting,
    Running,
    Stopped,
    Ended,
}

enum BuildMsg {
    Line(String),
    Done(Result<Value, String>),
    /// A waiting program's output ended: it exited (D-466).
    HostEnded,
}

/// Start a plan's program that waits for the debugger (D-458): its
/// standard error and output go to the console as they come; the first
/// output line `ready` takes gives `launch` its text. The program runs on.
fn start_host(
    b: &RunConfig,
    ready: crate::profile::WaitsFor,
    launch: crate::profile::DebugLaunch,
    tx: &std::sync::mpsc::Sender<BuildMsg>,
    waker: &Waker,
) -> Result<std::sync::Arc<std::sync::Mutex<std::process::Child>>, String> {
    use std::io::BufRead;
    let exit_tx = tx.clone();
    let mut cmd = std::process::Command::new(&b.program);
    cmd.args(&b.args)
        .envs(b.env.iter().cloned())
        .current_dir(&b.cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    // Its own process group, so ending it reaches what it started (a test
    // runner's host, which is what's debugged).
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    let mut child = cmd
        .spawn()
        .map_err(|e| format!("Can't run {}: {e}", b.program))?;
    if let Some(err) = child.stderr.take() {
        let (tx, w) = (tx.clone(), waker.clone());
        let _ = std::thread::Builder::new()
            .name("debug-host-err".into())
            .spawn(move || {
                for line in std::io::BufReader::new(err).lines().map_while(Result::ok) {
                    let _ = tx.send(BuildMsg::Line(line));
                    w.wake();
                }
            });
    }
    let out = child.stdout.take().expect("piped");
    let (tx, w) = (tx.clone(), waker.clone());
    std::thread::Builder::new()
        .name("debug-host".into())
        .spawn(move || {
            let mut launch = Some(launch);
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                let found = launch.is_some().then(|| ready(&line)).flatten();
                let _ = tx.send(BuildMsg::Line(line));
                // Only a ready line takes `launch`.
                if let Some(text) = found
                    && let Some(l) = launch.take()
                {
                    let _ = tx.send(BuildMsg::Done(l(&text)));
                }
                w.wake();
            }
            if launch.is_some() {
                let _ = tx.send(BuildMsg::Done(Err(
                    "It ended before it was ready to be debugged".into(),
                )));
            } else {
                let _ = tx.send(BuildMsg::HostEnded);
            }
            w.wake();
        })
        .map_err(|e| e.to_string())?;
    let child = std::sync::Arc::new(std::sync::Mutex::new(child));
    // Its exit, seen from the process: its output may stay open after it
    // ends (a test JVM it forked holds the pipe; D-479).
    let (watched, tx, w) = (child.clone(), exit_tx, waker.clone());
    let _ = std::thread::Builder::new()
        .name("debug-host-exit".into())
        .spawn(move || {
            loop {
                std::thread::sleep(std::time::Duration::from_millis(300));
                let done = watched
                    .lock()
                    .map(|mut c| !matches!(c.try_wait(), Ok(None)))
                    .unwrap_or(true);
                if done {
                    let _ = tx.send(BuildMsg::HostEnded);
                    w.wake();
                    return;
                }
            }
        });
    Ok(child)
}

/// What a request was for, to handle its reply.
enum Pending {
    Initialize,
    Launch,
    /// The breakpoints sent for a file (our ids, in order).
    SetBreakpoints(Vec<u64>),
    ConfigurationDone,
    Threads,
    StackTrace,
    /// The frame's scopes (for this refresh of it).
    Scopes(u64),
    /// Children for a tree's row with this reference (`None`: the frame's
    /// locals, for this refresh).
    Variables(VarTree, Option<i64>, u64),
    /// A watch's value: its row, for this refresh.
    Watch(usize, u64),
    /// Evaluate Expression's answer.
    Evaluate,
    /// Reload Changed Classes' answer (D-480).
    Reload,
    /// A value set: the frame tree's row, for this refresh (D-476).
    SetVariable(usize, u64),
    /// A hovered expression's value (the expression).
    Hover(String),
    /// Jump to Source's place for a variable (its name, for a notice).
    Locations(String),
    /// An Inspect window's value evaluated again at a stop, for this
    /// refresh.
    InspectEval(u32, u64),
    /// What the console's input gave (S14), and its completions for this
    /// text.
    Repl,
    /// An object a console message logged (S25): its fields, printed
    /// under it at this depth.
    ConsoleObject(usize),
    Completions(String),
    /// Instructions around one (its reference), for the Disassembly view.
    Disassemble(String),
    /// The Memory View's bytes, and an expression's address for it.
    ReadMemory,
    MemoryAddress(String),
    /// A logging breakpoint's stack (S19), and its message's expression
    /// `i`'s value.
    LogStack,
    LogEval(usize),
    /// Set Execution Point (S22): where a line's code can be jumped to,
    /// then the jump.
    GotoTargets,
    Goto,
    /// The console's jump (S22), done: the stack read again.
    Jumped,
    /// The debugger's thread list (S22), to resume these threads alone.
    ThreadList(Vec<i64>),
    /// An inline watch's value (S22): its index, for this refresh.
    InlineWatch(usize, u64),
    /// A thread's stack for Parallel Stacks (S22).
    ThreadStack(i64),
    Other,
}

/// What a stop's logging breakpoints log (S19), once their stack and
/// expressions are in; then the program runs on if none suspends.
#[derive(Debug, Default)]
struct LogJob {
    /// The lines in order: text, or an expression's value to come.
    pieces: Vec<LogPiece>,
    /// Requests not yet answered.
    left: usize,
    /// Run on afterwards (no breakpoint suspends): its thread.
    resume: Option<Option<i64>>,
    /// The stack to log after which piece.
    stack_after: Option<usize>,
}

#[derive(Debug)]
enum LogPiece {
    Text(String),
    /// An expression, and its value once evaluated.
    Expr(String, Option<String>),
    /// A line break between breakpoints' lines.
    Break,
    /// The stack, once it's in.
    Stack(Option<String>),
}

/// A log message's text and `{expressions}`.
fn message_pieces(message: &str) -> Vec<LogPiece> {
    let mut out = Vec::new();
    let mut rest = message;
    while let Some(i) = rest.find('{') {
        let Some(j) = rest[i..].find('}') else { break };
        if i > 0 {
            out.push(LogPiece::Text(rest[..i].to_string()));
        }
        out.push(LogPiece::Expr(rest[i + 1..i + j].trim().to_string(), None));
        rest = &rest[i + j + 1..];
    }
    if !rest.is_empty() {
        out.push(LogPiece::Text(rest.to_string()));
    }
    out
}

/// A frame as a line of text: Copy Stack's and a logged stack's.
pub fn frame_text(f: &StackFrame) -> String {
    let (label, detail) = frame_label(f);
    format!("{label}{detail}")
}

/// Which variables tree: the frame's (watches, locals, scopes), Evaluate
/// Expression's result, a hovered expression's value (D-179), or an
/// Inspect window's (S14).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum VarTree {
    Frame,
    Eval,
    Hover,
    /// An Inspect window's (S14), by its number.
    Inspect(u32),
}

/// A row of a variables tree.
#[derive(Clone, Debug, PartialEq)]
pub struct VarRow {
    pub depth: usize,
    pub var: Variable,
    pub expanded: bool,
}

impl VarRow {
    fn top(var: Variable) -> Self {
        Self {
            depth: 0,
            var,
            expanded: false,
        }
    }
}

/// The adapter to start: its executable, `adapterID`, and the language's
/// part of `launch`.
pub struct AdapterSpec {
    pub command: String,
    pub args: Vec<String>,
    pub transport: oxide_dap::Transport,
    pub adapter_id: &'static str,
    pub launch: Value,
    /// It has exception breakpoints to send (D-476).
    pub offers_exceptions: bool,
    /// Its console, if it has one (S14).
    pub console: Option<crate::language::DebugConsole>,
    /// Force Step Into's console commands (S19), if it needs any.
    pub force_step_into: Option<crate::language::ForceStepInto>,
    /// Set Execution Point's console command (S22), if DAP's `goto` isn't
    /// there.
    pub jump: Option<crate::language::JumpCommand>,
    /// Resuming some threads alone through the console (S22), if DAP's
    /// `singleThread` isn't there.
    pub continue_threads: Option<crate::language::ContinueThreads>,
}

pub struct Session {
    /// Its own, for its tab (several sessions at once, S14).
    pub id: u64,
    pub name: String,
    pub phase: Phase,
    /// Text for the Console tab, and how much of it is shown.
    pub console: String,
    build: Option<Receiver<BuildMsg>>,
    /// A plan's program that waits for the debugger (`DebugPlan::waits`),
    /// ended with the session.
    host: Option<std::sync::Arc<std::sync::Mutex<std::process::Child>>>,
    adapter: AdapterSpec,
    client: Option<DapClient>,
    /// Sessions the current one was started from (DAP's `startDebugging`,
    /// D-526: js-debug's for the program, the current one being a process
    /// it debugs): kept open, for further processes and the end.
    parents: Vec<DapClient>,
    pending: HashMap<u64, Pending>,
    launch_args: Option<Value>,
    /// The adapter answered `launch` (or `attach`).
    launched: bool,
    /// It attached to a running process (S14): Stop detaches from it,
    /// leaving it running, rather than ending it.
    pub attached: bool,
    /// The plan's build for Reload Changed Classes, and its run while
    /// it builds (D-480).
    reload: Option<RunConfig>,
    reloading: Option<Receiver<Result<(), String>>>,
    /// It can set variables' values (`supportsSetVariable`, D-476).
    can_set_values: bool,
    /// The frame's locals scope's reference (their parent, for Set Value).
    locals_ref: i64,
    pub thread: Option<i64>,
    /// The thread that stopped (Show Execution Point goes back to it).
    stopped_thread: Option<i64>,
    /// The program's threads (the Frames' picker).
    pub threads: Vec<protocol::Thread>,
    pub frames: Vec<StackFrame>,
    pub frame: usize,
    /// The frame's tree: the watches first (`watch_count` rows), then the
    /// locals, then other scopes.
    pub vars: Vec<VarRow>,
    pub watch_count: usize,
    /// Evaluate Expression's result, and a hovered expression's value.
    pub eval: Vec<VarRow>,
    /// Evaluate's answers so far (S26: an agent's evaluate waits for the
    /// next).
    pub eval_answers: u64,
    pub hover: Vec<VarRow>,
    /// The Inspect windows' trees (S14), by number.
    pub inspect: HashMap<u32, Vec<VarRow>>,
    /// The debugger console's text (S14): what was typed, its answers and
    /// the adapter's own messages.
    pub repl: String,
    /// The console's text as written (S25): each piece and what it is,
    /// for its colours, its links and the filter.
    pub repl_log: Vec<(crate::console::Kind, String)>,
    /// `console.group`s open (S25), for indenting.
    repl_depth: usize,
    /// It answers `completions` (`supportsCompletionsRequest`).
    can_complete: bool,
    /// It disassembles (`supportsDisassembleRequest`), reads memory
    /// (`supportsReadMemoryRequest`), takes instruction breakpoints
    /// (`supportsInstructionBreakpoints`) and steps by instruction
    /// (`supportsSteppingGranularity`) (S14).
    can_disassemble: bool,
    /// It jumps (`supportsGotoTargetsRequest`, S22: Set Execution Point).
    can_goto: bool,
    /// It resumes a thread alone (`supportsSingleThreadExecutionRequests`,
    /// S22: frozen threads stay stopped).
    can_single_thread: bool,
    /// Threads frozen (S22, IntelliJ's Freeze): Resume leaves them
    /// stopped. And why the program stopped last (the stopped thread's
    /// state in the picker).
    pub frozen: std::collections::HashSet<i64>,
    pub stop_reason: String,
    /// The locals' values when the program last stopped, and in which
    /// function (S22: inline values that changed).
    previous: HashMap<String, String>,
    previous_function: String,
    /// Every thread's stack at this stop (S22: Parallel Stacks), by id.
    pub all_stacks: HashMap<i64, Vec<StackFrame>>,
    /// The threads asked for again this stop: lldb-dap's first answer
    /// after a stop can be stale (a placeholder `Thread 1`, without the
    /// thread that stopped).
    threads_again: bool,
    /// The inline watches' values at this stop (S22), by their index,
    /// and their expressions (the debugger's list).
    pub inline_watch_values: HashMap<usize, String>,
    inline_exprs: Vec<String>,
    can_read_memory: bool,
    can_break_at_addresses: bool,
    can_step_instructions: bool,
    /// Disassembly that came for an instruction (its reference), new
    /// since the window last took it; and whether the Disassembly view
    /// follows this session (asked again at each stop and frame).
    disassembly: Option<(String, Vec<protocol::Instruction>)>,
    follow_disassembly: bool,
    /// The Memory View's (S14).
    pub memory: Option<Memory>,
    /// The console's completions for the text asked about, new since the
    /// window last took them.
    completions: Option<(String, Vec<(String, String)>)>,
    /// Counts refreshes of the frame's tree, so late answers for an older
    /// one are dropped.
    refresh: u64,
    /// The frames or variables changed: the window redraws them.
    pub changed: bool,
    /// The adapter's breakpoint ids, ours for each (S19).
    bp_ids: HashMap<i64, u64>,
    /// Breakpoints hit in this session (S19: dependent ones wait for
    /// theirs).
    hits: std::collections::HashSet<u64>,
    /// A stop's log, waiting for its stack and expressions (S19).
    log_job: Option<LogJob>,
    /// Values in hex (S19), and whether the adapter can
    /// (`supportsValueFormattingOptions`).
    pub hex: bool,
    can_format: bool,
}

/// What a session asks of the workbench.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// Show this place (stopped there, or a frame chosen); 0-based line.
    Show(PathBuf, usize),
    /// A file opened at a line (0-based): a console link clicked (S25).
    Open(PathBuf, Option<usize>),
    /// Execution moved on: no current line.
    Resumed,
    /// The toolbar asked for these; the workbench does them.
    RunToCursor,
    ShowEvaluate,
    ShowBreakpoints,
    /// A hovered expression's value arrived: show it.
    HoverValue,
    /// Edit the frame tree's row's value in place, there (D-476).
    EditValue(usize, Rect),
    /// The program stopped (a temporary breakpoint's work is done).
    Stopped,
    /// Debug this configuration again in the session's tab (Rerun, S14).
    Rerun(String),
    /// The Variables menu's (S14): put this on the clipboard; compare the
    /// clipboard with this value; Evaluate Expression with this; show
    /// this place (0-based line and column); a local's declaration (its
    /// first mention in the stopped function); a type's declaration (its
    /// name, as the debugger gives it); edit watch `i` in place, there.
    CopyText(String),
    CompareWithClipboard(String),
    Evaluate(String),
    GoTo(PathBuf, usize, usize),
    GoToLocal(String),
    GoToType(String),
    /// Show the Disassembly view's tab (making it if need be).
    ShowDisassembly,
    Notice(String),
    /// The session ended.
    Ended,
    /// A breakpoint hit that's removed once hit (S19).
    RemoveBreakpoint(u64),
    /// View as Hex chosen (S19): the setting switched.
    ToggleHex,
    /// Stopped at a breakpoint or an exception, not a step (S19: the
    /// Debugger page's Show and Focus on breakpoint).
    AtBreakpoint,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.end_host();
    }
}

impl Session {
    /// End a plan's waiting program, if it's still running.
    fn end_host(&mut self) {
        if let Some(h) = self.host.take()
            && let Ok(mut child) = h.lock()
        {
            // The whole group: what it started too.
            #[cfg(unix)]
            // SAFETY: kill only sends a signal to the group we started.
            unsafe {
                libc::kill(-(child.id() as i32), libc::SIGKILL);
            }
            #[cfg(windows)]
            let _ = std::process::Command::new("taskkill")
                .args(["/T", "/F", "/PID", &child.id().to_string()])
                .output();
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    fn new(id: u64, name: String, adapter: AdapterSpec) -> Self {
        Self {
            id,
            name,
            phase: Phase::Building,
            console: String::new(),
            build: None,
            host: None,
            adapter,
            client: None,
            parents: Vec::new(),
            pending: HashMap::new(),
            launch_args: None,
            launched: false,
            attached: false,
            can_set_values: false,
            reload: None,
            reloading: None,
            locals_ref: 0,
            thread: None,
            stopped_thread: None,
            threads: Vec::new(),
            frames: Vec::new(),
            frame: 0,
            vars: Vec::new(),
            watch_count: 0,
            eval: Vec::new(),
            eval_answers: 0,
            hover: Vec::new(),
            inspect: HashMap::new(),
            repl: String::new(),
            repl_log: Vec::new(),
            repl_depth: 0,
            can_complete: false,
            can_disassemble: false,
            can_goto: false,
            can_single_thread: false,
            frozen: Default::default(),
            stop_reason: String::new(),
            previous: HashMap::new(),
            previous_function: String::new(),
            inline_watch_values: HashMap::new(),
            all_stacks: HashMap::new(),
            threads_again: false,
            inline_exprs: Vec::new(),
            can_read_memory: false,
            can_break_at_addresses: false,
            can_step_instructions: false,
            disassembly: None,
            follow_disassembly: false,
            memory: None,
            completions: None,
            refresh: 0,
            changed: true,
            bp_ids: HashMap::new(),
            hits: std::collections::HashSet::new(),
            log_job: None,
            hex: false,
            can_format: false,
        }
    }

    /// A stop at breakpoints that need the IDE (S19): `None` when it's
    /// a plain stop; else whether it stops for the user. Logs what's
    /// asked, removes those hit once, and runs on past dependent ones
    /// whose breakpoint wasn't hit yet.
    fn breakpoint_stop(
        &mut self,
        hit: &[i64],
        thread: Option<i64>,
        rules: &[StopRule],
        out: &mut Vec<Effect>,
    ) -> Option<bool> {
        let hit: Vec<u64> = hit
            .iter()
            .filter_map(|a| self.bp_ids.get(a).copied())
            .collect();
        if hit.is_empty() {
            return None;
        }
        let rule = |id: u64| rules.iter().find(|r| r.id == id);
        if hit.iter().all(|id| rule(*id).is_none()) {
            self.hits.extend(&hit);
            return None;
        }
        // Dependent ones before their breakpoint: as if not there.
        let live: Vec<u64> = hit
            .iter()
            .copied()
            .filter(|id| {
                rule(*id)
                    .and_then(|r| r.after)
                    .is_none_or(|m| self.hits.contains(&m))
            })
            .collect();
        self.hits.extend(&live);
        let suspend = live.iter().any(|id| rule(*id).is_none_or(|r| r.suspend));
        let mut job = LogJob {
            resume: (!suspend).then_some(thread),
            ..Default::default()
        };
        for r in live.iter().filter_map(|id| rule(*id)) {
            if r.remove {
                out.push(Effect::RemoveBreakpoint(r.id));
            }
            if let Some(h) = &r.hit_line {
                if !job.pieces.is_empty() {
                    job.pieces.push(LogPiece::Break);
                }
                job.pieces.push(LogPiece::Text(h.clone()));
            }
            if let Some(m) = &r.message {
                if !job.pieces.is_empty() {
                    job.pieces.push(LogPiece::Break);
                }
                job.pieces.extend(message_pieces(m));
            }
            if r.stack && job.stack_after.is_none() {
                job.stack_after = Some(job.pieces.len());
                job.pieces.push(LogPiece::Stack(None));
            }
        }
        let needs_frame = job
            .pieces
            .iter()
            .any(|p| matches!(p, LogPiece::Expr(..) | LogPiece::Stack(_)));
        if needs_frame && let Some(t) = thread {
            job.left = 1;
            self.send("stackTrace", protocol::stack_trace(t), Pending::LogStack);
            self.log_job = Some(job);
        } else {
            self.log_job = Some(job);
            self.finish_log();
        }
        Some(suspend)
    }

    /// The stop's log, written once everything's in; then on, if asked.
    fn finish_log(&mut self) {
        let Some(job) = self.log_job.take_if(|j| j.left == 0) else {
            return;
        };
        let mut text = String::new();
        for p in &job.pieces {
            match p {
                LogPiece::Text(t) => text.push_str(t),
                LogPiece::Expr(e, v) => text.push_str(v.as_deref().unwrap_or(e)),
                LogPiece::Break => text.push('\n'),
                LogPiece::Stack(s) => {
                    if !text.is_empty() && !text.ends_with('\n') {
                        text.push('\n');
                    }
                    text.push_str(s.as_deref().unwrap_or(""));
                }
            }
        }
        if !text.is_empty() {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            // In the Console tab, with the program's output (IntelliJ's).
            self.output("breakpoint", &text);
        }
        if let Some(thread) = job.resume {
            let thread = thread.unwrap_or_else(|| self.thread_id());
            self.send("continue", json!({ "threadId": thread }), Pending::Other);
        }
    }

    fn rows(&mut self, tree: VarTree) -> &mut Vec<VarRow> {
        match tree {
            VarTree::Frame => &mut self.vars,
            VarTree::Eval => &mut self.eval,
            VarTree::Hover => &mut self.hover,
            VarTree::Inspect(n) => self.inspect.entry(n).or_default(),
        }
    }

    /// The selected frame's id.
    fn frame_id(&self) -> Option<i64> {
        self.frames.get(self.frame).map(|f| f.id)
    }

    /// Fill the frame's tree afresh: the watches (evaluated), then its
    /// scopes and locals as they arrive.
    fn refresh_frame(&mut self, watches: &[String]) {
        self.refresh += 1;
        let r = self.refresh;
        self.vars = watches
            .iter()
            .map(|w| {
                VarRow::top(Variable {
                    name: w.clone(),
                    value: "…".into(),
                    ty: None,
                    variables_reference: 0,
                    ..Default::default()
                })
            })
            .collect();
        self.watch_count = watches.len();
        self.changed = true;
        let Some(id) = self.frame_id() else { return };
        self.send("scopes", json!({ "frameId": id }), Pending::Scopes(r));
        for (i, w) in watches.iter().enumerate() {
            self.send(
                "evaluate",
                protocol::evaluate(w, Some(id), protocol::EvalContext::Watch),
                Pending::Watch(i, r),
            );
        }
        // Inline watches (S22): evaluated as watches are.
        for (i, e) in self.inline_exprs.clone().iter().enumerate() {
            self.send(
                "evaluate",
                protocol::evaluate(e, Some(id), protocol::EvalContext::Watch),
                Pending::InlineWatch(i, r),
            );
        }
        // Inspect windows of an expression: evaluated again here, as a
        // watch is; those of a value that has none keep what they showed.
        let exprs: Vec<(u32, String)> = self
            .inspect
            .iter()
            .filter_map(|(n, rows)| Some((*n, rows.first()?.var.evaluate_name.clone()?)))
            .collect();
        for (n, e) in exprs {
            self.send(
                "evaluate",
                protocol::evaluate(&e, Some(id), protocol::EvalContext::Watch),
                Pending::InspectEval(n, r),
            );
        }
    }

    /// Execution moved on: nothing to show until it stops again.
    fn resumed(&mut self) {
        // What the locals were (S22), to mark those that change.
        if !self.vars.is_empty() {
            self.previous_function = self.frame_function();
            self.previous = self
                .locals()
                .map(|v| (v.name.clone(), v.value.clone()))
                .collect();
        }
        self.inline_watch_values.clear();
        self.all_stacks.clear();
        self.frames.clear();
        self.vars.clear();
        self.watch_count = 0;
        self.hover.clear();
        // An Inspect window keeps its value's row, closed: what it held
        // can't be opened while the program runs.
        for rows in self.inspect.values_mut() {
            rows.truncate(1);
            if let Some(r) = rows.first_mut() {
                r.expanded = false;
                r.var.variables_reference = 0;
            }
        }
        self.refresh += 1;
        self.changed = true;
    }

    /// The locals (no watches, no scopes): what inline values show.
    pub fn locals(&self) -> impl Iterator<Item = &Variable> {
        self.vars
            .iter()
            .skip(self.watch_count)
            .filter(|r| r.depth == 0 && !(r.var.value.is_empty() && r.var.ty.is_none()))
            .map(|r| &r.var)
    }

    /// Follow a process the adapter debugs in a session of its own (DAP's
    /// `startDebugging`, D-526): connected to where the adapter listens,
    /// initialized and launched (or attached) with the configuration it
    /// gave; the current session kept as a parent. The window shows the
    /// newest.
    fn follow(&mut self, addr: &str, args: &Value, waker: &Waker) -> Result<(), String> {
        let w = waker.clone();
        let child = DapClient::connect(addr, move || w.wake())
            .map_err(|e| format!("Can't reach the debugger at {addr}: {e}"))?;
        if let Some(old) = self.client.replace(child) {
            self.parents.push(old);
        }
        self.pending.clear();
        let mut config = args["configuration"].clone();
        if let Some(o) = config.as_object_mut() {
            o.insert(
                "request".into(),
                args.get("request")
                    .cloned()
                    .unwrap_or_else(|| "launch".into()),
            );
        }
        self.launch_args = Some(config);
        self.launched = false;
        self.thread = None;
        self.threads.clear();
        self.frames.clear();
        self.changed = true;
        let id = self.adapter.adapter_id;
        self.send("initialize", protocol::initialize(id), Pending::Initialize);
        Ok(())
    }

    /// End the sessions the current one came from.
    fn end_parents(&mut self) {
        for mut p in self.parents.drain(..) {
            p.request("disconnect", json!({ "terminateDebuggee": true }));
            p.close();
        }
    }

    /// Let the adapter go once what's queued (a `disconnect`) is sent
    /// (S14: an attached program must hear it to be detached from).
    fn close_client(&mut self) {
        if let Some(c) = self.client.take() {
            c.close();
        }
    }

    fn send(&mut self, command: &str, mut args: Value, what: Pending) {
        // Show integers as hex (S19), where the adapter formats values.
        if self.hex
            && self.can_format
            && matches!(command, "variables" | "evaluate" | "stackTrace")
            && args.is_object()
        {
            args["format"] = json!({ "hex": true });
        }
        if let Some(c) = &mut self.client {
            let seq = c.request(command, args);
            self.pending.insert(seq, what);
        }
    }

    fn say(&mut self, line: &str) {
        self.console.push_str(line);
        if !line.ends_with('\n') {
            self.console.push('\n');
        }
        self.changed = true;
    }

    /// Output from the adapter: the program's (`stdout`, `stderr`) to the
    /// Console; the debugger's own messages (`console`, `important`) to
    /// its console where it has one (S14), as IntelliJ's LLDB tab.
    fn output(&mut self, category: &str, text: &str) {
        self.output_event(&json!({ "category": category, "output": text }));
    }

    /// A piece of the console's text.
    fn repl_add(&mut self, kind: crate::console::Kind, text: &str) {
        self.repl.push_str(text);
        self.repl_log.push((kind, text.to_string()));
        self.changed = true;
    }

    /// An `output` event (S25: the console's groups, indented; its
    /// severity; the line it came from, as a link; an object logged, its
    /// fields under it).
    fn output_event(&mut self, body: &Value) {
        use crate::console::Kind;
        let (category, text) = protocol::output(body);
        if category == "telemetry" {
            return;
        }
        let to_console = self.adapter.console.is_some()
            && matches!(
                category.as_str(),
                "console" | "important" | "stderr" | "stdout"
            )
            && (body.get("group").is_some()
                || body.get("source").is_some()
                || body.get("variablesReference").is_some()
                || matches!(category.as_str(), "console" | "important"));
        if !to_console {
            self.console.push_str(&text);
            self.changed = true;
            return;
        }
        let group = body["group"].as_str().unwrap_or("");
        if group == "end" {
            self.repl_depth = self.repl_depth.saturating_sub(1);
            if text.trim().is_empty() {
                return;
            }
        }
        let kind = match category.as_str() {
            "stderr" => Kind::Err,
            "important" => Kind::System,
            _ => Kind::Out,
        };
        let pad = "  ".repeat(self.repl_depth);
        let mark = match group {
            "start" => "▾ ",
            "startCollapsed" => "▸ ",
            _ => "",
        };
        // Where it was logged, as a link at the end of its first line.
        let place = body["source"]["path"].as_str().and_then(|p| {
            let line = body["line"].as_u64()?;
            Some(format!("{p}:{line}"))
        });
        let body_text = text.strip_suffix('\n').unwrap_or(&text);
        let mut out = String::new();
        for (i, line) in body_text.split('\n').enumerate() {
            out.push_str(&pad);
            if i == 0 {
                out.push_str(mark);
            }
            out.push_str(line);
            if i == 0
                && let Some(p) = &place
            {
                out.push_str(&format!("  {p}"));
            }
            out.push('\n');
        }
        if !self.repl.is_empty() && !self.repl.ends_with('\n') {
            self.repl_add(kind, "\n");
        }
        self.repl_add(kind, &out);
        if matches!(group, "start" | "startCollapsed") {
            self.repl_depth += 1;
        }
        // An object: its fields, one level, under it.
        if let Some(r) = body["variablesReference"].as_i64().filter(|r| *r > 0) {
            let depth = self.repl_depth + 1;
            self.send(
                "variables",
                json!({ "variablesReference": r }),
                Pending::ConsoleObject(depth),
            );
        }
    }

    /// Read the Memory View's window again (S14).
    fn read_memory(&mut self) {
        let Some(m) = &self.memory else { return };
        let args = json!({
            "memoryReference": m.reference,
            "offset": m.offset,
            "count": MEMORY_WINDOW,
        });
        self.send("readMemory", args, Pending::ReadMemory);
    }

    /// Look at memory from `reference` (an address, or what an adapter
    /// gave a variable), from its start.
    fn memory_at(&mut self, reference: String) {
        self.memory = Some(Memory {
            reference,
            message: "…".into(),
            ..Default::default()
        });
        self.read_memory();
    }

    /// Ask for the instructions around the selected frame's (S14), a
    /// screenful either side.
    fn disassemble(&mut self) -> bool {
        let Some(ip) = self
            .frames
            .get(self.frame)
            .and_then(|f| f.instruction_pointer.clone())
        else {
            return false;
        };
        self.send(
            "disassemble",
            json!({
                "memoryReference": ip,
                "instructionOffset": -48,
                "instructionCount": 128,
                "resolveSymbols": true,
            }),
            Pending::Disassemble(ip),
        );
        true
    }

    /// The selected frame's place.
    pub fn place(&self) -> Option<(PathBuf, usize)> {
        let f = self.frames.get(self.frame)?;
        Some((f.path.clone()?, f.line.saturating_sub(1) as usize))
    }

    /// A thread to act on.
    /// The selected frame's function, as inline values look for it.
    fn frame_function(&self) -> String {
        self.frames
            .get(self.frame)
            .map(|f| frame_label(f).0)
            .and_then(|l| l.split(':').next().map(str::to_string))
            .unwrap_or_default()
    }

    fn thread_id(&self) -> i64 {
        self.thread.unwrap_or(0)
    }
}

/// Take a session's build's and adapter's news (its breakpoints as
/// `sources` and `exceptions` say); return what the workbench should do.
#[allow(clippy::type_complexity)]
fn poll_session(
    s: &mut Session,
    watches: &[String],
    (sources, exception_filters, addresses): (
        &[(PathBuf, Vec<u64>, Vec<SourceBreakpoint>)],
        &Option<(Vec<String>, Vec<String>)>,
        &Option<Value>,
    ),
    waker: Option<&Waker>,
    verified: &mut Vec<(u64, bool)>,
    rules: &[StopRule],
) -> Vec<Effect> {
    let mut out = Vec::new();
    // The build.
    let msgs: Vec<BuildMsg> = s
        .build
        .as_ref()
        .map(|r| r.try_iter().collect())
        .unwrap_or_default();
    for m in msgs {
        match m {
            BuildMsg::Line(l) => s.say(&l),
            // Ended before the debugger reached it (a program that
            // didn't wait): nothing will (D-466).
            BuildMsg::HostEnded if !s.launched && s.phase != Phase::Ended => {
                let e = "The program ended before the debugger attached".to_string();
                s.say(&e);
                s.phase = Phase::Ended;
                s.client = None;
                s.build = None;
                out.push(Effect::Notice(e));
                out.push(Effect::Ended);
            }
            // The program that waited ended after the debugger reached
            // it: the session's over (an adapter that follows the
            // programs it starts, one after another, waits for more
            // until told; D-479).
            BuildMsg::HostEnded if s.phase != Phase::Ended => {
                s.say("The program ended");
                s.send("disconnect", json!({}), Pending::Other);
                s.phase = Phase::Ended;
                s.close_client();
                s.build = None;
                s.resumed();
                out.push(Effect::Resumed);
                out.push(Effect::Ended);
            }
            BuildMsg::HostEnded => {}
            // Already ended (its exit was seen first).
            BuildMsg::Done(Err(_)) if s.phase == Phase::Ended => {}
            BuildMsg::Done(Err(e)) => {
                s.say(&e);
                s.phase = Phase::Ended;
                s.end_host();
                s.build = None;
                out.push(Effect::Notice(e));
                out.push(Effect::Ended);
            }
            BuildMsg::Done(Ok(mut launch)) => {
                // A waiting host's output keeps coming.
                if s.host.is_none() {
                    s.build = None;
                }
                // The language's part under the profile's.
                let mut merged = s.adapter.launch.clone();
                crate::language::merge(&mut merged, &launch);
                launch = merged;
                // An adapter that's already running (VS Code's
                // `debugServer`: a port, or `host:port`): connected
                // to, nothing started (D-466).
                let server = launch
                    .as_object_mut()
                    .and_then(|o| o.remove("debugServer"))
                    .and_then(|v| match v {
                        Value::Number(n) => n.as_u64().map(|p| format!("127.0.0.1:{p}")),
                        Value::String(a) => Some(a),
                        _ => None,
                    });
                if let Some(addr) = server {
                    let Some(w) = waker.cloned() else { continue };
                    match DapClient::connect(&addr, move || w.wake()) {
                        Ok(c) => {
                            s.client = Some(c);
                            s.phase = Phase::Starting;
                            s.launch_args = Some(launch);
                            let id = s.adapter.adapter_id;
                            s.send("initialize", protocol::initialize(id), Pending::Initialize);
                            s.say(&format!("Debugging with the debugger at {addr}"));
                        }
                        Err(e) => {
                            let e = format!("Can't reach the debugger at {addr}: {e}");
                            s.say(&e);
                            s.phase = Phase::Ended;
                            out.push(Effect::Notice(e));
                            out.push(Effect::Ended);
                        }
                    }
                    continue;
                }
                let Some(path) = oxide_dap::find_adapter(&s.adapter.command) else {
                    let e = format!(
                        "Can't find the debugger `{}` (Settings ▸ Languages & Frameworks)",
                        s.adapter.command
                    );
                    s.say(&e);
                    s.phase = Phase::Ended;
                    out.push(Effect::Notice(e));
                    out.push(Effect::Ended);
                    continue;
                };
                let Some(w) = waker.cloned() else { continue };
                // In the program's folder: an adapter that builds what
                // it debugs (Delve) builds there (D-416).
                let cwd = launch["cwd"].as_str().map(PathBuf::from);
                match DapClient::start(
                    &path,
                    &s.adapter.args,
                    cwd.as_deref(),
                    s.adapter.transport,
                    move || w.wake(),
                ) {
                    Ok(c) => {
                        s.client = Some(c);
                        s.phase = Phase::Starting;
                        s.launch_args = Some(launch);
                        let id = s.adapter.adapter_id;
                        s.send("initialize", protocol::initialize(id), Pending::Initialize);
                        s.say(&format!("Debugging with {}", path.display()));
                    }
                    Err(e) => {
                        let e = format!("Can't start {}: {e}", path.display());
                        s.say(&e);
                        s.phase = Phase::Ended;
                        out.push(Effect::Notice(e));
                        out.push(Effect::Ended);
                    }
                }
            }
        }
    }
    // Reload Changed Classes' build (D-480).
    if let Some(done) = s.reloading.as_ref().and_then(|r| r.try_recv().ok()) {
        match done {
            Ok(()) if s.phase != Phase::Ended => {
                s.send("reloadChangedClasses", json!({}), Pending::Reload);
            }
            Ok(()) => s.reloading = None,
            Err(e) => {
                s.say(&e);
                s.reloading = None;
                out.push(Effect::Notice(
                    "Reload Changed Classes: the build failed".into(),
                ));
            }
        }
    }
    // The adapter.
    let events = s.client.as_ref().map(|c| c.poll()).unwrap_or_default();
    for ev in events {
        match ev {
            DapEvent::Response {
                seq,
                success,
                message,
                body,
                command,
            } => {
                let what = s.pending.remove(&seq).unwrap_or(Pending::Other);
                // An expression that can't be evaluated says why, as
                // its value.
                if !success {
                    let why = message.clone().unwrap_or_else(|| "can't evaluate".into());
                    let err = |name: String| {
                        VarRow::top(Variable {
                            name,
                            value: format!("error: {why}"),
                            ..Default::default()
                        })
                    };
                    match what {
                        Pending::Watch(i, r) if r == s.refresh && i < s.vars.len() => {
                            let name = s.vars[i].var.name.clone();
                            s.vars[i] = err(name);
                            s.changed = true;
                            continue;
                        }
                        Pending::Evaluate => {
                            let name = s
                                .eval
                                .first()
                                .map(|r| r.var.name.clone())
                                .unwrap_or_default();
                            s.eval = vec![err(name)];
                            s.eval_answers += 1;
                            s.changed = true;
                            continue;
                        }
                        Pending::Hover(_) => continue,
                        // A logged expression that failed: why, in its place.
                        Pending::LogEval(i) => {
                            if let Some(job) = s.log_job.as_mut() {
                                job.left = job.left.saturating_sub(1);
                                if let Some(LogPiece::Expr(_, val)) = job.pieces.get_mut(i) {
                                    *val = Some(format!("<{why}>"));
                                }
                            }
                            s.finish_log();
                            continue;
                        }
                        Pending::LogStack => {
                            if let Some(job) = s.log_job.as_mut() {
                                job.left = job.left.saturating_sub(1);
                            }
                            s.finish_log();
                            continue;
                        }
                        // The console's line failed: its reason, in the console.
                        Pending::Repl => {
                            s.repl_add(crate::console::Kind::Err, &format!("{why}\n"));
                            continue;
                        }
                        Pending::ConsoleObject(_) => continue,
                        Pending::Disassemble(_) => {
                            out.push(Effect::Notice(format!("Can't disassemble: {why}")));
                            continue;
                        }
                        Pending::ReadMemory | Pending::MemoryAddress(_) => {
                            if let Some(m) = &mut s.memory {
                                m.message = format!("Can't read memory: {why}");
                                m.bytes.clear();
                                m.changed.clear();
                                m.fresh = true;
                            }
                            s.changed = true;
                            continue;
                        }
                        Pending::Completions(_) => continue,
                        Pending::Locations(name) => {
                            out.push(Effect::Notice(format!("No source for '{name}'")));
                            continue;
                        }
                        Pending::InspectEval(n, r) if r == s.refresh => {
                            if let Some(row) =
                                s.inspect.get_mut(&n).and_then(|rows| rows.first_mut())
                            {
                                row.var.value = format!("error: {why}");
                                row.var.variables_reference = 0;
                            }
                            s.changed = true;
                            continue;
                        }
                        _ => {}
                    }
                }
                if !success {
                    // The adapter's whole reason, not just its summary.
                    let why = oxide_dap::protocol::error_text(message.as_deref(), &body);
                    if !matches!(what, Pending::Other) {
                        s.say(&format!("{command} failed: {why}"));
                    }
                    if matches!(what, Pending::Reload) {
                        s.reloading = None;
                        out.push(Effect::Notice(format!("Couldn't reload classes: {why}")));
                    }
                    if matches!(what, Pending::SetVariable(..)) {
                        out.push(Effect::Notice(format!("Couldn't set the value: {why}")));
                    }
                    if matches!(what, Pending::Launch) {
                        s.phase = Phase::Ended;
                        s.end_host();
                        out.push(Effect::Notice(format!(
                            "The debugger couldn't launch it: {why}"
                        )));
                        out.push(Effect::Ended);
                    }
                    continue;
                }
                match what {
                    Pending::Initialize => {
                        s.can_set_values = body["supportsSetVariable"].as_bool() == Some(true);
                        s.can_format =
                            body["supportsValueFormattingOptions"].as_bool() == Some(true);
                        s.can_complete = body["supportsCompletionsRequest"].as_bool() == Some(true);
                        let says = |k: &str| body[k].as_bool() == Some(true);
                        s.can_disassemble = says("supportsDisassembleRequest");
                        s.can_goto = says("supportsGotoTargetsRequest");
                        s.can_single_thread = says("supportsSingleThreadExecutionRequests");
                        s.can_read_memory = says("supportsReadMemoryRequest");
                        s.can_break_at_addresses = says("supportsInstructionBreakpoints");
                        s.can_step_instructions = says("supportsSteppingGranularity");
                        let mut args = s.launch_args.take().unwrap_or(json!({}));
                        // `"request": "attach"`: to a running program
                        // (D-458), as DAP's launch configurations say.
                        let request = match args.as_object_mut().and_then(|o| o.remove("request")) {
                            Some(r) if r == "attach" => {
                                s.attached = true;
                                "attach"
                            }
                            _ => "launch",
                        };
                        s.send(request, args, Pending::Launch);
                    }
                    Pending::SetBreakpoints(ids) => {
                        for (id, b) in ids.iter().zip(protocol::breakpoints(&body)) {
                            verified.push((*id, b.verified));
                            if let Some(a) = b.id {
                                s.bp_ids.insert(a, *id);
                            }
                        }
                    }
                    Pending::LogStack => {
                        let frames = protocol::stack_frames(&body);
                        let top = frames.first().map(|f| f.id);
                        let stack: String = frames
                            .iter()
                            .map(|f| format!("\t{}\n", frame_text(f)))
                            .collect();
                        let mut evals = Vec::new();
                        if let Some(job) = s.log_job.as_mut() {
                            job.left -= 1;
                            for (i, p) in job.pieces.iter_mut().enumerate() {
                                match p {
                                    LogPiece::Stack(v) => *v = Some(stack.clone()),
                                    LogPiece::Expr(e, _) => evals.push((i, e.clone())),
                                    _ => {}
                                }
                            }
                            job.left += evals.len();
                        }
                        for (i, e) in evals {
                            s.send(
                                "evaluate",
                                protocol::evaluate(&e, top, protocol::EvalContext::Watch),
                                Pending::LogEval(i),
                            );
                        }
                        s.finish_log();
                    }
                    Pending::LogEval(i) => {
                        let v = protocol::evaluated(&body).value;
                        if let Some(job) = s.log_job.as_mut() {
                            job.left = job.left.saturating_sub(1);
                            if let Some(LogPiece::Expr(_, val)) = job.pieces.get_mut(i) {
                                *val = Some(v);
                            }
                        }
                        s.finish_log();
                    }
                    Pending::Threads => {
                        let threads = protocol::threads(&body);
                        // A stale list (the stopped thread missing): asked
                        // again, once a stop.
                        if s.phase == Phase::Stopped
                            && !s.threads_again
                            && s.stopped_thread
                                .is_some_and(|t| threads.iter().all(|x| x.id != t))
                        {
                            s.threads_again = true;
                            s.send("threads", json!({}), Pending::Threads);
                            continue;
                        }
                        s.threads = threads;
                        s.changed = true;
                        // Every thread's stack (S22: Parallel Stacks).
                        if s.phase == Phase::Stopped {
                            let ids: Vec<i64> = s.threads.iter().map(|t| t.id).collect();
                            for t in ids {
                                s.send(
                                    "stackTrace",
                                    protocol::stack_trace(t),
                                    Pending::ThreadStack(t),
                                );
                            }
                        }
                        if s.thread.is_none() {
                            s.thread = s.threads.first().map(|t| t.id);
                            if let Some(t) = s.thread {
                                s.send("stackTrace", protocol::stack_trace(t), Pending::StackTrace);
                            }
                        }
                    }
                    Pending::StackTrace => {
                        s.frames = protocol::stack_frames(&body);
                        // The first frame with source (not a library's).
                        s.frame = s.frames.iter().position(|f| f.path.is_some()).unwrap_or(0);
                        s.refresh_frame(watches);
                        if s.follow_disassembly {
                            s.disassemble();
                        }
                        if let Some((p, l)) = s.place() {
                            out.push(Effect::Show(p, l));
                        }
                    }
                    Pending::Scopes(r) if r == s.refresh => {
                        let scopes = protocol::scopes(&body);
                        // Locals at the top level (after the watches);
                        // other scopes as rows to open, last.
                        let locals = scopes
                            .iter()
                            .position(|sc| sc.name.to_lowercase().contains("local"))
                            .unwrap_or(0);
                        s.vars
                            .extend(scopes.iter().enumerate().filter(|(i, _)| *i != locals).map(
                                |(_, sc)| {
                                    VarRow::top(Variable {
                                        name: sc.name.clone(),
                                        value: String::new(),
                                        ty: None,
                                        variables_reference: sc.variables_reference,
                                        ..Default::default()
                                    })
                                },
                            ));
                        s.changed = true;
                        if let Some(sc) = scopes.get(locals) {
                            s.locals_ref = sc.variables_reference;
                            s.send(
                                "variables",
                                json!({ "variablesReference": sc.variables_reference }),
                                Pending::Variables(VarTree::Frame, None, r),
                            );
                        }
                    }
                    Pending::Variables(tree, parent, r)
                        if tree != VarTree::Frame || r == s.refresh =>
                    {
                        let vars = protocol::variables(&body);
                        let at = s.watch_count;
                        let rows = s.rows(tree);
                        match parent {
                            None => {
                                let new: Vec<VarRow> = vars.into_iter().map(VarRow::top).collect();
                                let at = at.min(rows.len());
                                rows.splice(at..at, new);
                            }
                            Some(reference) => {
                                if let Some(i) = rows.iter().position(|row| {
                                    row.var.variables_reference == reference && row.expanded
                                }) {
                                    let depth = rows[i].depth + 1;
                                    let new: Vec<VarRow> = vars
                                        .into_iter()
                                        .map(|v| VarRow {
                                            depth,
                                            var: v,
                                            expanded: false,
                                        })
                                        .collect();
                                    rows.splice(i + 1..i + 1, new);
                                }
                            }
                        }
                        s.changed = true;
                    }
                    Pending::Watch(i, r) if r == s.refresh && i < s.watch_count => {
                        let mut v = protocol::evaluated(&body);
                        v.name = s.vars[i].var.name.clone();
                        s.vars[i] = VarRow::top(v);
                        s.changed = true;
                    }
                    Pending::SetVariable(i, r) if r == s.refresh => {
                        let rows = s.rows(VarTree::Frame);
                        if let Some(row) = rows.get_mut(i) {
                            if let Some(v) = body["value"].as_str() {
                                row.var.value = v.to_string();
                            }
                            if let Some(t) = body["type"].as_str() {
                                row.var.ty = Some(t.to_string());
                            }
                            if let Some(n) = body["variablesReference"].as_i64() {
                                row.var.variables_reference = n;
                            }
                        }
                        s.changed = true;
                    }
                    Pending::SetVariable(..) => {}
                    // Set Execution Point (S22): the first target jumped
                    // to; the adapter stops there and says so.
                    Pending::GotoTargets => {
                        match body["targets"].as_array().and_then(|t| t.first()) {
                            Some(target) => {
                                let id = target["id"].clone();
                                let t = s.thread_id();
                                s.send(
                                    "goto",
                                    json!({ "threadId": t, "targetId": id }),
                                    Pending::Goto,
                                );
                            }
                            None => out.push(Effect::Notice(
                                "No code on that line to set the execution point to".into(),
                            )),
                        }
                    }
                    Pending::Goto => {}
                    Pending::ThreadStack(t) => {
                        if s.phase == Phase::Stopped {
                            s.all_stacks.insert(t, protocol::stack_frames(&body));
                            s.changed = true;
                        }
                    }
                    Pending::InlineWatch(i, r) => {
                        if r == s.refresh {
                            let v = protocol::evaluated(&body);
                            s.inline_watch_values.insert(i, v.value);
                            s.changed = true;
                        }
                    }
                    // Frozen threads (S22): the others continued by the
                    // console's command, from its thread list.
                    Pending::ThreadList(run) => {
                        let listing = body["result"].as_str().unwrap_or_default().to_string();
                        if let Some(c) = s
                            .adapter
                            .continue_threads
                            .and_then(|f| (f.command)(&listing, &run))
                        {
                            s.send(
                                "evaluate",
                                protocol::evaluate(&c, None, protocol::EvalContext::Repl),
                                Pending::Other,
                            );
                        }
                    }
                    // The console's jump done (S22): the frames again, as
                    // after a stop.
                    Pending::Jumped => {
                        let t = s.thread_id();
                        s.send("stackTrace", protocol::stack_trace(t), Pending::StackTrace);
                    }
                    Pending::Reload => {
                        s.reloading = None;
                        let n = body["reloaded"].as_u64().unwrap_or(0);
                        for m in body["messages"].as_array().into_iter().flatten() {
                            if let Some(m) = m.as_str() {
                                s.say(m);
                            }
                        }
                        let failed = body["failed"].as_bool() == Some(true);
                        let text = match (failed, n) {
                            (true, _) => "Reload Changed Classes: some couldn't be reloaded (see the Console)".to_string(),
                            (false, 0) => "Reload Changed Classes: nothing changed".to_string(),
                            (false, 1) => "Reloaded 1 class".to_string(),
                            (false, n) => format!("Reloaded {n} classes"),
                        };
                        s.say(&text);
                        out.push(Effect::Notice(text));
                    }
                    Pending::Evaluate => {
                        let mut v = protocol::evaluated(&body);
                        v.name = s
                            .eval
                            .first()
                            .map(|r| r.var.name.clone())
                            .unwrap_or_default();
                        s.eval = vec![VarRow::top(v)];
                        s.eval_answers += 1;
                        s.changed = true;
                    }
                    Pending::Hover(expr) => {
                        let mut v = protocol::evaluated(&body);
                        v.name = expr;
                        s.hover = vec![VarRow::top(v)];
                        s.changed = true;
                        out.push(Effect::HoverValue);
                    }
                    // The Disassembly view's instructions (S14).
                    Pending::Disassemble(ip) => {
                        s.disassembly = Some((ip, protocol::instructions(&body)));
                        s.changed = true;
                    }
                    // The Memory View's bytes (S14): those that differ from what was
                    // read at the same address before marked.
                    Pending::ReadMemory => {
                        if let (Some(m), Some((start, bytes))) =
                            (&mut s.memory, protocol::memory(&body))
                        {
                            let before = |a: u64| {
                                let i = a.checked_sub(m.start)? as usize;
                                m.bytes.get(i).copied().flatten()
                            };
                            let had = !m.bytes.is_empty();
                            m.changed = bytes
                                .iter()
                                .enumerate()
                                .map(|(i, b)| {
                                    had && b.is_some()
                                        && before(start + i as u64)
                                            .is_some_and(|old| Some(old) != *b)
                                })
                                .collect();
                            m.start = start;
                            m.bytes = bytes;
                            m.message = if m.bytes.is_empty() {
                                "No memory there".into()
                            } else {
                                String::new()
                            };
                            m.fresh = true;
                            s.changed = true;
                        }
                    }
                    // An expression's address: its memory reference, else the
                    // address in its value.
                    Pending::MemoryAddress(expr) => {
                        let reference = body["memoryReference"]
                            .as_str()
                            .map(str::to_string)
                            .or_else(|| {
                                body["result"]
                                    .as_str()
                                    .and_then(protocol::address_in)
                                    .map(|a| format!("0x{a:x}"))
                            });
                        match reference {
                            Some(r) => s.memory_at(r),
                            None => {
                                if let Some(m) = &mut s.memory {
                                    m.message = format!("'{expr}' has no address");
                                    m.fresh = true;
                                }
                                s.changed = true;
                            }
                        }
                    }
                    // The console's answer (S14).
                    Pending::Repl => {
                        if let Some(r) = body["result"].as_str().filter(|r| !r.is_empty()) {
                            let mut r = r.to_string();
                            if !r.ends_with('\n') {
                                r.push('\n');
                            }
                            s.repl_add(crate::console::Kind::Out, &r);
                        }
                        // An object answered: its fields under it.
                        if let Some(v) = body["variablesReference"].as_i64().filter(|v| *v > 0) {
                            s.send(
                                "variables",
                                json!({ "variablesReference": v }),
                                Pending::ConsoleObject(1),
                            );
                        }
                    }
                    Pending::ConsoleObject(depth) => {
                        let pad = "  ".repeat(depth);
                        let mut out = String::new();
                        for v in body["variables"].as_array().into_iter().flatten().take(100) {
                            let name = v["name"].as_str().unwrap_or("");
                            let value = v["value"].as_str().unwrap_or("");
                            out.push_str(&format!("{pad}{name}: {value}\n"));
                        }
                        if !out.is_empty() {
                            s.repl_add(crate::console::Kind::System, &out);
                        }
                    }
                    // Its completions: each target's label, and what it puts in.
                    Pending::Completions(text) => {
                        let items = body["targets"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|t| {
                                let label = t["label"].as_str()?.to_string();
                                let insert = t["text"]
                                    .as_str()
                                    .map_or_else(|| label.clone(), str::to_string);
                                Some((label, insert))
                            })
                            .collect();
                        s.completions = Some((text, items));
                        s.changed = true;
                    }
                    // Jump to Source's place (DAP's `locations`).
                    Pending::Locations(name) => match body["source"]["path"].as_str() {
                        Some(p) => out.push(Effect::GoTo(
                            PathBuf::from(p),
                            body["line"].as_u64().unwrap_or(1).saturating_sub(1) as usize,
                            body["column"].as_u64().unwrap_or(1).saturating_sub(1) as usize,
                        )),
                        None => out.push(Effect::Notice(format!("No source for '{name}'"))),
                    },
                    // An Inspect window's value at this stop: its tree starts again
                    // from it.
                    Pending::InspectEval(n, r) if r == s.refresh => {
                        if let Some(rows) = s.inspect.get_mut(&n)
                            && let Some(first) = rows.first()
                        {
                            let mut v = protocol::evaluated(&body);
                            v.name = first.var.name.clone();
                            v.evaluate_name = first.var.evaluate_name.clone();
                            *rows = vec![VarRow::top(v)];
                        }
                        s.changed = true;
                    }
                    Pending::Scopes(_)
                    | Pending::Variables(..)
                    | Pending::Watch(..)
                    | Pending::InspectEval(..) => {}
                    Pending::Launch => s.launched = true,
                    Pending::ConfigurationDone | Pending::Other => {}
                }
            }
            DapEvent::Event { event, body } => match event.as_str() {
                "initialized" => {
                    for (p, ids, bps) in sources {
                        s.send(
                            "setBreakpoints",
                            protocol::set_breakpoints(p, bps),
                            Pending::SetBreakpoints(ids.clone()),
                        );
                    }
                    if let Some((f, functions)) = exception_filters {
                        s.send(
                            "setExceptionBreakpoints",
                            json!({ "filters": f }),
                            Pending::Other,
                        );
                        // Panics and the like (D-613): functions.
                        if !functions.is_empty() {
                            s.send(
                                "setFunctionBreakpoints",
                                Breakpoints::function_breakpoints_args(functions),
                                Pending::Other,
                            );
                        }
                    }
                    // Instruction breakpoints (S14).
                    if let Some(args) = addresses {
                        s.send("setInstructionBreakpoints", args.clone(), Pending::Other);
                    }
                    s.send("configurationDone", json!({}), Pending::ConfigurationDone);
                    s.phase = Phase::Running;
                }
                "stopped" => {
                    // Breakpoints the IDE acts on (S19): logged, removed,
                    // or run past without stopping for the user.
                    let st = protocol::stopped(&body);
                    if st.reason == "breakpoint"
                        && s.breakpoint_stop(&st.hit, st.thread, rules, &mut out) == Some(false)
                    {
                        continue;
                    }
                    // A breakpoint or an exception, not a step or a
                    // pause asked for: a sound (D-377).
                    if !matches!(
                        body["reason"].as_str(),
                        Some("step" | "pause" | "entry" | "goto")
                    ) {
                        crate::sounds::event(crate::sounds::SoundEvent::DebuggerStopped);
                        out.push(Effect::AtBreakpoint);
                    }
                    let st = protocol::stopped(&body);
                    s.phase = Phase::Stopped;
                    s.thread = st.thread.or(s.thread);
                    s.stopped_thread = s.thread;
                    s.stop_reason = st.reason.clone();
                    s.threads_again = false;
                    // The Memory View, as it is now (S14).
                    s.read_memory();
                    s.resumed();
                    // The threads for the picker; the stopped one's stack.
                    s.send("threads", json!({}), Pending::Threads);
                    if let Some(t) = s.thread {
                        s.send("stackTrace", protocol::stack_trace(t), Pending::StackTrace);
                    }
                    out.push(Effect::Stopped);
                }
                "continued" => {
                    s.phase = Phase::Running;
                    s.resumed();
                    out.push(Effect::Resumed);
                }
                "output" => s.output_event(&body),
                "breakpoint" => {
                    // Placed (or not) later, e.g. when its library loads.
                    let _ = body;
                }
                "exited" => {
                    let code = body["exitCode"].as_i64().unwrap_or(0);
                    s.say(&format!("Process finished with exit code {code}"));
                }
                "terminated" => {
                    s.phase = Phase::Ended;
                    s.send("disconnect", json!({}), Pending::Other);
                    s.close_client();
                    s.end_parents();
                    s.resumed();
                    out.push(Effect::Resumed);
                    out.push(Effect::Ended);
                }
                _ => {}
            },
            DapEvent::Request {
                seq,
                command,
                arguments,
            } => {
                // A process to debug in a session of its own (D-526);
                // nothing else asked for is supported (runInTerminal).
                let addr = s
                    .client
                    .as_ref()
                    .and_then(|c| c.address())
                    .map(str::to_string);
                let ok = command == "startDebugging" && addr.is_some() && waker.is_some();
                if let Some(c) = &mut s.client {
                    c.respond(seq, &command, ok, json!({}));
                }
                if ok
                    && let (Some(addr), Some(w)) = (addr, waker)
                    && let Err(e) = s.follow(&addr, &arguments, w)
                {
                    s.say(&e);
                }
            }
            DapEvent::Closed => {
                if s.phase != Phase::Ended {
                    s.say("The debugger exited");
                    s.phase = Phase::Ended;
                    s.client = None;
                    out.push(Effect::Resumed);
                    out.push(Effect::Ended);
                }
            }
        }
    }
    // The sessions the current one came from (D-526): more processes
    // to follow, their output, and the end of the whole.
    let from_parents: Vec<(usize, DapEvent)> = s
        .parents
        .iter()
        .enumerate()
        .flat_map(|(i, p)| p.poll().into_iter().map(move |e| (i, e)))
        .collect();
    for (i, ev) in from_parents {
        match ev {
            DapEvent::Request {
                seq,
                command,
                arguments,
            } => {
                let addr = s.parents[i].address().map(str::to_string);
                let ok = command == "startDebugging" && addr.is_some() && waker.is_some();
                s.parents[i].respond(seq, &command, ok, json!({}));
                if ok
                    && let (Some(addr), Some(w)) = (addr, waker)
                    && let Err(e) = s.follow(&addr, &arguments, w)
                {
                    s.say(&e);
                }
            }
            DapEvent::Event { event, body } if event == "output" => s.output_event(&body),
            // The first session's end is the program's.
            DapEvent::Event { event, .. } if event == "terminated" && i == 0 => {
                if s.phase != Phase::Ended {
                    s.phase = Phase::Ended;
                    s.client = None;
                    s.end_parents();
                    s.resumed();
                    out.push(Effect::Resumed);
                    out.push(Effect::Ended);
                }
                break;
            }
            _ => {}
        }
    }
    out
}

/// End a session: the adapter told to end the program (and what it
/// started), the rest let go.
fn end_session(s: &mut Session) {
    if s.phase == Phase::Ended {
        return;
    }
    // An attached process is detached from, and runs on (S14).
    s.send(
        "disconnect",
        json!({ "terminateDebuggee": !s.attached }),
        Pending::Other,
    );
    s.phase = Phase::Ended;
    s.say(if s.attached { "Detached" } else { "Stopped" });
    s.close_client();
    s.end_parents();
    s.build = None;
    s.end_host();
}

// ── The Debug tool window's widgets ─────────────────────────────────────

const ROW: f32 = 22.0;

/// What the window's controls (and the workbench's actions) ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Resume,
    Pause,
    Stop,
    /// A console link's file (S25), at a line (0-based).
    OpenAt(PathBuf, Option<usize>),
    StepOver,
    StepInto,
    StepOut,
    /// Force Step Into (S19): into code the stepping filters skip.
    ForceStepInto,
    /// Copy Stack (S19): the thread's frames, as text, to the clipboard.
    CopyStack,
    /// The Frames' menu (S19), at this point; Copy Stack chosen in it.
    FramesMenu((f32, f32)),
    Frame(usize),
    /// Expand or collapse a row of a tree.
    Toggle(VarTree, usize),
    /// Show this thread's stack (its index in the picker).
    Thread(usize),
    AddWatch(String),
    RemoveWatch(usize),
    /// Evaluate Expression: evaluate this in the selected frame.
    Evaluate(String),
    /// Evaluate's other mode (S22): an expression or a code fragment.
    EvalMode,
    /// Evaluate in a window of its own (S22), several at once.
    EvaluateInWindow(String),
    /// The toolbar's Run to Cursor, Evaluate and View Breakpoints: the
    /// workbench does them (it knows the caret).
    RunToCursor,
    /// Set Execution Point (S22): the stopped thread to go on from this
    /// line of this file (0-based), its code not run.
    SetExecutionPoint(PathBuf, usize),
    ShowEvaluate,
    ShowBreakpoints,
    /// Set Value on the frame tree's row, its value's place (D-476).
    SetValue(usize, Rect),
    /// Rerun the session (⌘R, S14): its configuration again, in its tab.
    Rerun,
    /// Mute Breakpoints on or off (S14).
    Mute,
    /// The toolbar's More (⋮) menu, and a row chosen in it.
    More,
    /// A view's tab dragged from one place to another (S22).
    MoveView(usize, usize),
    /// Freeze or Unfreeze the shown thread (S22).
    FreezeThread,
    /// A frame of a thread chosen in Parallel Stacks (S22): the thread
    /// and the frame's index in its stack.
    StackFrameOf(i64, usize),
    MoreChosen(usize),
    /// Show Execution Point (⌥F10, S14): the stopped thread's top frame.
    ShowExecutionPoint,
    /// A session's tab chosen or closed (S14).
    SelectSession(usize),
    CloseSession(usize),
    /// A row's menu asked for (a right-click there, at this point of its
    /// tree's window), and a row of it chosen (S14).
    RowMenu(VarTree, usize, (f32, f32)),
    RowAction(VarTree, usize, usize),
    /// The console (S14): a line entered; its text as typed (completions
    /// are asked for); an expression evaluated there from elsewhere
    /// (Evaluate in Console), its tab shown.
    ReplInput(String),
    ReplTyped(String),
    ReplComplete(String),
    EvaluateInConsole(String),
    /// The Disassembly view (S14): shown for the selected frame; a step
    /// by instruction (F8, F7 with it focused); an instruction breakpoint
    /// at an address added or removed.
    ShowDisassembly,
    StepOverInstruction,
    StepIntoInstruction,
    ToggleAddressBreakpoint(u64),
    /// The Memory View (S14): go to an address or an expression's; move
    /// earlier (-1) or later (1); show a variable's memory.
    MemoryGo(String),
    MemoryPage(i64),
    ShowInMemory(String),
}

type Requests = Rc<RefCell<Vec<Request>>>;

/// A box of Parallel Stacks (S22): frames some threads share, from the
/// outermost; the threads; the boxes that branch from it.
#[derive(Clone, Debug, PartialEq)]
pub struct StackBox {
    /// Each frame's label, and how deep it is from the threads' first
    /// frame (their stacks' last).
    pub frames: Vec<(String, usize)>,
    pub threads: Vec<i64>,
    pub children: Vec<usize>,
}

/// All threads' stacks merged as CLion's Parallel Stacks (S22): stacks
/// sharing their outer frames share boxes, branching where they part; a
/// box runs on while its threads stay together. In depth-first order.
pub fn parallel_stacks(threads: &[i64], stacks: &HashMap<i64, Vec<StackFrame>>) -> Vec<StackBox> {
    // A trie of frames from the outermost: (label, threads, children).
    struct Node {
        label: String,
        threads: Vec<i64>,
        children: Vec<usize>,
    }
    let mut nodes: Vec<Node> = Vec::new();
    let mut roots: Vec<usize> = Vec::new();
    for &t in threads {
        let Some(frames) = stacks.get(&t) else {
            continue;
        };
        let mut at: Option<usize> = None;
        for f in frames.iter().rev() {
            let label = frame_label(f).0;
            let siblings = match at {
                None => &roots,
                Some(p) => &nodes[p].children,
            };
            let found = siblings.iter().copied().find(|&c| nodes[c].label == label);
            let n = match found {
                Some(n) => n,
                None => {
                    nodes.push(Node {
                        label,
                        threads: Vec::new(),
                        children: Vec::new(),
                    });
                    let n = nodes.len() - 1;
                    match at {
                        None => roots.push(n),
                        Some(p) => nodes[p].children.push(n),
                    }
                    n
                }
            };
            nodes[n].threads.push(t);
            at = Some(n);
        }
    }
    // Chains with the same threads into one box each.
    let mut out: Vec<StackBox> = Vec::new();
    let mut stack: Vec<(usize, Option<usize>, usize)> =
        roots.iter().rev().map(|&r| (r, None, 0)).collect();
    while let Some((n, parent, depth)) = stack.pop() {
        let mut b = StackBox {
            frames: vec![(nodes[n].label.clone(), depth)],
            threads: nodes[n].threads.clone(),
            children: Vec::new(),
        };
        let (mut cur, mut d) = (n, depth);
        while nodes[cur].children.len() == 1 {
            let c = nodes[cur].children[0];
            if nodes[c].threads != nodes[cur].threads {
                break;
            }
            d += 1;
            b.frames.push((nodes[c].label.clone(), d));
            cur = c;
        }
        out.push(b);
        let me = out.len() - 1;
        if let Some(p) = parent {
            out[p].children.push(me);
        }
        for &c in nodes[cur].children.iter().rev() {
            stack.push((c, Some(me), d + 1));
        }
    }
    out
}

/// Parallel Stacks' view (S22), as CLion's: the boxes as a tree growing
/// up, the outermost frames' boxes at the bottom and where threads part
/// above them; each a header (its thread, or how many) over its frames,
/// the innermost first; the shown thread's boxes outlined in the accent;
/// a frame clicked chosen in its thread.
struct ParallelStacks {
    boxes: Vec<StackBox>,
    names: HashMap<i64, String>,
    /// Each thread's stack's length (a frame's index from its depth).
    lens: HashMap<i64, usize>,
    current: Option<i64>,
    requests: Requests,
    /// Each box's rect, from the last layout (window px).
    rects: Vec<Rect>,
}

const PS_BOX_W: f32 = 250.0;
const PS_ROW: f32 = 18.0;
const PS_GAP: f32 = 28.0;
/// Frames a box shows at most (then "… and n more").
const PS_MAX_FRAMES: usize = 12;

impl ParallelStacks {
    fn box_h(b: &StackBox) -> f32 {
        let rows = b.frames.len().min(PS_MAX_FRAMES) + usize::from(b.frames.len() > PS_MAX_FRAMES);
        (rows + 1) as f32 * PS_ROW + 8.0
    }

    /// Each box's place (from the widget's top left): roots side by side
    /// along the bottom, children above their box, a subtree as wide as
    /// its leaves.
    fn layout(&self) -> Vec<Rect> {
        let n = self.boxes.len();
        let mut is_child = vec![false; n];
        for b in &self.boxes {
            for &c in &b.children {
                is_child[c] = true;
            }
        }
        fn leaves(boxes: &[StackBox], i: usize) -> usize {
            if boxes[i].children.is_empty() {
                1
            } else {
                boxes[i].children.iter().map(|&c| leaves(boxes, c)).sum()
            }
        }
        // Each level's height: its tallest box.
        let mut depth = vec![0usize; n];
        let mut order: Vec<usize> = (0..n).filter(|&i| !is_child[i]).collect();
        let mut k = 0;
        while k < order.len() {
            let i = order[k];
            for &c in &self.boxes[i].children {
                depth[c] = depth[i] + 1;
                order.push(c);
            }
            k += 1;
        }
        let levels = depth.iter().copied().max().map_or(0, |d| d + 1);
        let mut level_h = vec![0.0f32; levels];
        for i in 0..n {
            level_h[depth[i]] = level_h[depth[i]].max(Self::box_h(&self.boxes[i]));
        }
        let level_y: Vec<f32> = level_h
            .iter()
            .scan(PS_GAP / 2.0, |y, h| {
                let at = *y;
                *y += h + PS_GAP;
                Some(at)
            })
            .collect();
        // Upside down: level 0 along the bottom, boxes sitting on their
        // level's line.
        let total = level_y
            .last()
            .zip(level_h.last())
            .map_or(0.0, |(y, h)| y + h)
            + PS_GAP / 2.0;
        let level_y: Vec<f32> = level_y
            .iter()
            .zip(&level_h)
            .map(|(y, h)| total - y - h)
            .collect();
        let slot = PS_BOX_W + PS_GAP;
        let mut rects = vec![Rect::default(); n];
        fn place(
            me: &ParallelStacks,
            i: usize,
            x0: f32,
            depth: &[usize],
            level_y: &[f32],
            slot: f32,
            rects: &mut [Rect],
        ) {
            let span = leaves(&me.boxes, i) as f32 * slot;
            let x = x0 + (span - PS_BOX_W) / 2.0;
            let h = ParallelStacks::box_h(&me.boxes[i]);
            // On its level's bottom line (a level is its tallest box).
            let level_bottom = level_y[depth[i]]
                + me.boxes
                    .iter()
                    .enumerate()
                    .filter(|(k, _)| depth[*k] == depth[i])
                    .map(|(_, b)| ParallelStacks::box_h(b))
                    .fold(0.0, f32::max);
            rects[i] = Rect::new(x, level_bottom - h, PS_BOX_W, h);
            let mut cx = x0;
            for &c in &me.boxes[i].children {
                place(me, c, cx, depth, level_y, slot, rects);
                cx += leaves(&me.boxes, c) as f32 * slot;
            }
        }
        let mut x = PS_GAP / 2.0;
        for i in (0..n).filter(|&i| !is_child[i]) {
            place(self, i, x, &depth, &level_y, slot, &mut rects);
            x += leaves(&self.boxes, i) as f32 * slot;
        }
        rects
    }
}

impl Widget for ParallelStacks {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut oxide_ui::kit::MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let r = self.layout();
        let w = r.iter().map(|r| r.x + r.w).fold(0.0, f32::max) + PS_GAP / 2.0;
        let h = r.iter().map(|r| r.y + r.h).fold(0.0, f32::max) + PS_GAP / 2.0;
        (w.max(200.0), h.max(60.0))
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = oxide_ui::kit::widgets::ui_style(12.0);
        if self.boxes.is_empty() {
            let l = cx.text.shape_line(
                "Every thread's stack shows here when the program stops",
                &[],
                theme::TEXT_MUTED.get(),
                &style,
                s,
            );
            cx.text.paint_line(cx.scene, &l, (b.x + 10.0, b.y + 8.0));
            self.rects.clear();
            return;
        }
        let local = self.layout();
        self.rects = local
            .iter()
            .map(|r| Rect::new(b.x + r.x, b.y + r.y, r.w, r.h))
            .collect();
        // The edges: up from a box, across, up into each child.
        for (i, bx) in self.boxes.iter().enumerate() {
            let p = self.rects[i];
            for &c in &bx.children {
                let q = self.rects[c];
                let (px, py) = ((p.x + p.w / 2.0).round(), p.y);
                let (qx, qy) = ((q.x + q.w / 2.0).round(), q.y + q.h);
                let mid = ((py + qy) / 2.0).round();
                let line = theme::BORDER.get();
                cx.scene
                    .quad(Quad::fill(Rect::new(px, mid, 1.0, py - mid), line));
                cx.scene.quad(Quad::fill(
                    Rect::new(px.min(qx), mid, (qx - px).abs() + 1.0, 1.0),
                    line,
                ));
                cx.scene
                    .quad(Quad::fill(Rect::new(qx, qy, 1.0, mid - qy), line));
            }
        }
        for (i, bx) in self.boxes.iter().enumerate() {
            let r = self.rects[i];
            let mine = self.current.is_some_and(|t| bx.threads.contains(&t));
            let border = if mine { theme::ACCENT } else { theme::BORDER };
            cx.scene.quad(
                Quad::fill(r, theme::PANEL.get())
                    .rounded(6.0)
                    .border(if mine { 2.0 } else { 1.0 }, border.get()),
            );
            cx.scene
                .push_clip(Rect::new(r.x + 4.0, r.y, r.w - 8.0, r.h));
            let header = if bx.threads.len() == 1 {
                self.names
                    .get(&bx.threads[0])
                    .cloned()
                    .unwrap_or_else(|| format!("Thread {}", bx.threads[0]))
            } else {
                format!("{} threads", bx.threads.len())
            };
            let bold = oxide_render::TextStyle {
                weight: 600.0,
                ..oxide_ui::kit::widgets::ui_style(12.0)
            };
            let h = cx
                .text
                .shape_line(&header, &[], theme::TEXT_MUTED.get(), &bold, s);
            cx.text.paint_line(cx.scene, &h, (r.x + 8.0, r.y + 4.0));
            // The innermost first, as a stack reads.
            for (k, (label, _)) in bx.frames.iter().rev().take(PS_MAX_FRAMES).enumerate() {
                let l = cx
                    .text
                    .shape_line(label, &[], theme::UI_TEXT.get(), &style, s);
                let y = r.y + 4.0 + (k + 1) as f32 * PS_ROW;
                cx.text.paint_line(cx.scene, &l, (r.x + 8.0, y));
            }
            if bx.frames.len() > PS_MAX_FRAMES {
                let more = format!("… and {} more", bx.frames.len() - PS_MAX_FRAMES);
                let l = cx
                    .text
                    .shape_line(&more, &[], theme::TEXT_MUTED.get(), &style, s);
                let y = r.y + 4.0 + (PS_MAX_FRAMES + 1) as f32 * PS_ROW;
                cx.text.paint_line(cx.scene, &l, (r.x + 8.0, y));
            }
            cx.scene.pop_clip();
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let Event::MouseDown { pos, .. } = event else {
            return false;
        };
        let Some(i) = self.rects.iter().position(|r| contains_point(r, *pos)) else {
            return false;
        };
        let r = self.rects[i];
        let row = ((pos.1 - r.y - 4.0) / PS_ROW).floor() as isize - 1;
        let bx = &self.boxes[i];
        // Rows run from the innermost frame.
        let Some((_, depth)) = (row >= 0 && (row as usize) < PS_MAX_FRAMES)
            .then(|| bx.frames.iter().rev().nth(row as usize))
            .flatten()
        else {
            return true;
        };
        // The shown thread if it's one of the box's, else its first.
        let t = self
            .current
            .filter(|t| bx.threads.contains(t))
            .unwrap_or(bx.threads[0]);
        if let Some(len) = self.lens.get(&t)
            && *depth < *len
        {
            self.requests
                .borrow_mut()
                .push(Request::StackFrameOf(t, len - 1 - depth));
            cx.set_needs_display();
        }
        true
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label("Parallel Stacks".to_string());
    }

    oxide_ui::impl_as_any!();
}

fn contains_point(r: &Rect, p: (f32, f32)) -> bool {
    p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h
}

/// The stack: a frame per row, its function and place.
struct Frames {
    frames: Vec<StackFrame>,
    selected: usize,
    /// Where it was drawn (window px), for tooltips.
    top: f32,
    requests: Requests,
}

/// A variables tree: name = value, expandable rows chevroned. The frame's
/// starts with the watches (their names in the watch colour; Delete
/// removes one).
struct Vars {
    tree: VarTree,
    /// The rows it shows start this far into its tree's (S22: Separate
    /// Watches splits the frame's tree in two); its requests name rows
    /// of the whole tree.
    offset: usize,
    /// How many of the rows are watches.
    watches: usize,
    rows: Vec<VarRow>,
    selected: Option<usize>,
    message: String,
    requests: Requests,
    /// Where each drawn row's value starts (x, from the row's left edge),
    /// for Set Value's editor.
    value_x: std::collections::HashMap<usize, f32>,
}

/// A frame as IntelliJ shows it: the function's own name (with its line,
/// if it has source), then the file.
/// A variable's row text: `name = value  type`; a scope (Globals,
/// Registers) is just its name.
fn var_text(v: &Variable) -> String {
    if v.value.is_empty() && v.ty.is_none() {
        v.name.clone()
    } else {
        let ty = v.ty.as_ref().map(|t| format!("  {t}")).unwrap_or_default();
        format!("{} = {}{ty}", v.name, v.value)
    }
}

fn frame_label(f: &StackFrame) -> (String, String) {
    // The path before any generics or argument list, then its last
    // segment (two for a closure, `{closure#0}`).
    let end = f.name.find(['<', '(']).unwrap_or(f.name.len());
    let segs: Vec<&str> = f.name[..end].split("::").collect();
    let keep = if segs.last().is_some_and(|s| s.starts_with('{')) {
        2
    } else {
        1
    };
    let start = segs.len().saturating_sub(keep);
    let func = if end == 0 || segs.len() <= keep {
        f.name.clone()
    } else {
        let skip: usize = segs[..start].iter().map(|s| s.len() + 2).sum();
        f.name[skip..].to_string()
    };
    match &f.path {
        Some(p) => (
            format!("{func}:{}", f.line),
            format!(
                ", {}",
                p.file_name()
                    .map_or_else(String::new, |n| n.to_string_lossy().into_owned())
            ),
        ),
        None => (func, String::new()),
    }
}

impl Widget for Frames {
    /// The selected row, for the scroll view it's laid out in to follow
    /// the keys (D-1141).
    fn selection_rect(&self) -> Option<oxide_render::Rect> {
        (!self.frames.is_empty())
            .then(|| oxide_render::Rect::new(0.0, self.selected as f32 * ROW, 1.0, ROW))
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

    /// The widest frame's width, so the pane scrolls sideways (D-187).
    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let style = ui_style(12.0);
        let widest = self
            .frames
            .iter()
            .map(|f| {
                let (name, place) = frame_label(f);
                let text = format!("{name}{place}");
                cx.text
                    .shape_line(&text, &[], theme::UI_TEXT.get(), &style, cx.scale)
                    .width
                    / cx.scale
            })
            .fold(0.0, f32::max);
        (widest + 20.0, self.frames.len().max(1) as f32 * ROW)
    }

    fn accepts_focus(&self) -> bool {
        true
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        let i = ((pos.1 - self.top) / ROW).floor();
        (i >= 0.0)
            .then(|| self.frames.get(i as usize).map(|f| f.name.clone()))
            .flatten()
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = ui_style(12.0);
        self.top = b.y;
        if self.frames.is_empty() {
            let l = cx
                .text
                .shape_line("Not stopped", &[], theme::TEXT_MUTED.get(), &style, s);
            cx.text.paint_line(cx.scene, &l, (b.x + 10.0, b.y + 4.0));
            return;
        }
        for (i, f) in self.frames.iter().enumerate() {
            let y = b.y + i as f32 * ROW;
            if i == self.selected {
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(b.x + 2.0, y, b.w - 4.0, ROW),
                        theme::SELECTION.get(),
                    )
                    .rounded(4.0),
                );
            }
            let (name, place) = frame_label(f);
            let text = format!("{name}{place}");
            let muted = if f.path.is_some() {
                theme::UI_TEXT
            } else {
                theme::TEXT_MUTED
            };
            let l = cx.text.shape_line_styled(
                &text,
                &[
                    (
                        0..name.len(),
                        SpanStyle {
                            color: muted.get(),
                            ..Default::default()
                        },
                    ),
                    (
                        name.len()..text.len(),
                        SpanStyle {
                            color: theme::UI_TEXT_SECONDARY.get(),
                            ..Default::default()
                        },
                    ),
                ],
                theme::UI_TEXT.get(),
                &style,
                s,
            );
            cx.scene.push_clip(Rect::new(b.x, y, b.w, ROW));
            cx.text
                .paint_line(cx.scene, &l, (b.x + 10.0, y + (ROW - l.height / s) / 2.0));
            cx.scene.pop_clip();
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { pos, button, .. } => {
                let i = ((pos.1 - cx.bounds().y) / ROW).floor();
                if i >= 0.0 && (i as usize) < self.frames.len() {
                    self.requests.borrow_mut().push(Request::Frame(i as usize));
                }
                // Its menu (S19): Copy Stack.
                if *button == winit::event::MouseButton::Right
                    || (cfg!(target_os = "macos") && cx.modifiers().control_key())
                {
                    self.requests.borrow_mut().push(Request::FramesMenu(*pos));
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, _cx: &mut EventCx, action: &Action) -> bool {
        let n = self.frames.len();
        if n == 0 {
            return false;
        }
        // ⌘C: Copy Stack (S19).
        if *action == actions::COPY {
            self.requests.borrow_mut().push(Request::CopyStack);
            return true;
        }
        let to = if *action == actions::MOVE_DOWN {
            (self.selected + 1).min(n - 1)
        } else if *action == actions::MOVE_UP {
            self.selected.saturating_sub(1)
        } else {
            return false;
        };
        // Selected at once (the owner selects it too as it switches
        // frames), so the scroll view follows the keys (D-1141).
        self.selected = to;
        self.requests.borrow_mut().push(Request::Frame(to));
        true
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::MOVE_DOWN
            || *action == actions::MOVE_UP
            || (*action == actions::COPY && !self.frames.is_empty())
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Frames");
    }

    oxide_ui::impl_as_any!();
}

impl Widget for Vars {
    /// The selected row, for the scroll view it's laid out in to follow
    /// the keys (D-1141).
    fn selection_rect(&self) -> Option<oxide_render::Rect> {
        self.selected
            .map(|i| oxide_render::Rect::new(0.0, i as f32 * ROW, 1.0, ROW))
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

    /// The widest row's width, so the pane scrolls sideways (D-187). Only
    /// the first rows are shaped: past them a huge expansion stays cheap.
    fn measure(&mut self, cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let style = ui_style(12.0);
        let widest = self
            .rows
            .iter()
            .take(2000)
            .map(|r| {
                let w = cx
                    .text
                    .shape_line(
                        &var_text(&r.var),
                        &[],
                        theme::UI_TEXT.get(),
                        &style,
                        cx.scale,
                    )
                    .width
                    / cx.scale;
                8.0 + r.depth as f32 * 16.0 + 18.0 + w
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
        let style = ui_style(12.0);
        let clip = cx.scene.current_clip().intersect(&b);
        if self.rows.is_empty() {
            let l = cx
                .text
                .shape_line(&self.message, &[], theme::TEXT_MUTED.get(), &style, s);
            cx.text.paint_line(cx.scene, &l, (b.x + 10.0, b.y + 4.0));
            return;
        }
        let first = (((clip.y - b.y) / ROW).floor().max(0.0)) as usize;
        let last = ((((clip.y + clip.h) - b.y) / ROW).ceil() as usize).min(self.rows.len());
        for i in first..last {
            let r = &self.rows[i];
            let y = b.y + i as f32 * ROW;
            if Some(i) == self.selected {
                cx.scene.quad(
                    Quad::fill(
                        Rect::new(b.x + 2.0, y, b.w - 4.0, ROW),
                        theme::SELECTION.get(),
                    )
                    .rounded(4.0),
                );
            }
            let x = b.x + 8.0 + r.depth as f32 * 16.0;
            if r.var.variables_reference != 0 {
                let icon = if r.expanded {
                    oxide_ui::icons::chevron_down()
                } else {
                    oxide_ui::icons::chevron_right()
                };
                cx.text
                    .paint_icon(cx.scene, icon, (x, y + (ROW - 16.0) / 2.0), 16.0, 1.0);
            }
            let name = r.var.name.clone();
            let name_color = if i < self.watches {
                oxide_ui::theme::DEBUG_WATCH
            } else {
                oxide_ui::theme::DEBUG_VARIABLE
            };
            let ty = r
                .var
                .ty
                .clone()
                .map(|t| format!("  {t}"))
                .unwrap_or_default();
            let text = var_text(&r.var);
            let value_at = (name.len() + 3).min(text.len());
            let ty_at = text.len() - ty.len().min(text.len() - value_at);
            let l = cx.text.shape_line_styled(
                &text,
                &[
                    (
                        0..name.len(),
                        SpanStyle {
                            color: name_color.get(),
                            ..Default::default()
                        },
                    ),
                    (
                        value_at..ty_at,
                        SpanStyle {
                            color: theme::UI_TEXT.get(),
                            ..Default::default()
                        },
                    ),
                    (
                        ty_at..text.len(),
                        SpanStyle {
                            color: theme::UI_TEXT_SECONDARY.get(),
                            ..Default::default()
                        },
                    ),
                ],
                theme::UI_TEXT_SECONDARY.get(),
                &style,
                s,
            );
            cx.scene.push_clip(Rect::new(b.x, y, b.w, ROW));
            cx.text
                .paint_line(cx.scene, &l, (x + 18.0, y + (ROW - l.height / s) / 2.0));
            cx.scene.pop_clip();
            if value_at < ty_at {
                let before =
                    cx.text
                        .shape_line(&text[..value_at], &[], theme::UI_TEXT.get(), &style, s);
                self.value_x.insert(i, x + 18.0 + before.width / s - b.x);
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown {
                pos,
                click_count,
                button,
            } => {
                let i = ((pos.1 - cx.bounds().y) / ROW).floor();
                // ⌃-click is a right-click on macOS: the row's menu (S14).
                let right = *button == winit::event::MouseButton::Right
                    || (cfg!(target_os = "macos") && cx.modifiers().control_key());
                if right {
                    if i >= 0.0 && (i as usize) < self.rows.len() {
                        let i = i as usize;
                        let me = cx.id();
                        cx.focus(me);
                        self.selected = Some(i);
                        self.requests.borrow_mut().push(Request::RowMenu(
                            self.tree,
                            i + self.offset,
                            *pos,
                        ));
                        cx.set_needs_display();
                    } else if self.tree == VarTree::Frame {
                        // Below the rows: New Watch and the like.
                        self.requests.borrow_mut().push(Request::RowMenu(
                            self.tree,
                            usize::MAX,
                            *pos,
                        ));
                    }
                    return true;
                }
                if i >= 0.0 && (i as usize) < self.rows.len() {
                    let i = i as usize;
                    let me = cx.id();
                    cx.focus(me);
                    self.selected = Some(i);
                    let chevron_x = cx.bounds().x + 8.0 + self.rows[i].depth as f32 * 16.0 + 18.0;
                    if pos.0 < chevron_x || *click_count == 2 {
                        self.requests
                            .borrow_mut()
                            .push(Request::Toggle(self.tree, i + self.offset));
                    }
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseUp { .. } | Event::MouseDragged { .. } => true,
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let n = self.rows.len();
        if n == 0 {
            return false;
        }
        let i = self.selected.unwrap_or(0);
        if *action == actions::MOVE_DOWN {
            self.selected = Some((i + 1).min(n - 1));
        } else if *action == actions::MOVE_UP {
            self.selected = Some(i.saturating_sub(1));
        } else if *action == actions::MOVE_RIGHT || *action == actions::MOVE_LEFT {
            let open = self.rows[i].expanded;
            if (*action == actions::MOVE_RIGHT) != open {
                self.requests
                    .borrow_mut()
                    .push(Request::Toggle(self.tree, i + self.offset));
            }
        } else if (*action == actions::DELETE_BACKWARD || *action == actions::DELETE_FORWARD)
            && i < self.watches
        {
            self.requests
                .borrow_mut()
                .push(Request::RemoveWatch(i + self.offset));
        } else if *action == SET_VALUE && self.tree == VarTree::Frame && i >= self.watches {
            let b = cx.bounds();
            let x = self.value_x.get(&i).copied().unwrap_or(120.0);
            let at = Rect::new(b.x + x - 2.0, b.y + i as f32 * ROW, 1.0, ROW);
            self.requests
                .borrow_mut()
                .push(Request::SetValue(i + self.offset, at));
        } else if let Some(id) = row_key(action) {
            // Copy Value (⌘C), Jump to Source (F4, ⌘↓), Jump to Type
            // Source (⇧F4): the selected row's (S14).
            self.requests
                .borrow_mut()
                .push(Request::RowAction(self.tree, i + self.offset, id));
        } else {
            return false;
        }
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_DOWN,
            actions::MOVE_UP,
            actions::MOVE_LEFT,
            actions::MOVE_RIGHT,
        ]
        .contains(action)
            || ((*action == actions::DELETE_BACKWARD || *action == actions::DELETE_FORWARD)
                && self.selected.is_some_and(|i| i < self.watches))
            || (row_key(action).is_some() && self.selected.is_some_and(|i| i < self.rows.len()))
            || (*action == SET_VALUE
                && self.tree == VarTree::Frame
                && self.selected.is_some_and(|i| {
                    i >= self.watches
                        && self
                            .rows
                            .get(i)
                            .is_some_and(|r| r.depth > 0 || !r.var.value.is_empty())
                }))
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Tree);
        cx.node.set_label("Variables");
    }

    oxide_ui::impl_as_any!();
}

/// The Memory View's grid (S14), as CLion's: a row per 16 bytes, its
/// address, the bytes in hex in two groups of eight, then as text; bytes
/// that changed since the last stop in their own colour, unreadable ones
/// `??`.
struct MemoryGrid {
    memory: Memory,
}

const MEMORY_ROW: f32 = 18.0;

impl MemoryGrid {
    /// The first row's address (16-byte aligned) and how many rows.
    fn rows(&self) -> (u64, usize) {
        let first = self.memory.start & !15;
        let n = (self.memory.start - first) as usize + self.memory.bytes.len();
        (first, n.div_ceil(16))
    }

    /// Row `r`'s text, and the ranges of its changed bytes (in the text).
    fn row(&self, r: usize) -> (String, Vec<std::ops::Range<usize>>) {
        let (first, _) = self.rows();
        let at = first + r as u64 * 16;
        let mut text = format!("{at:016x}  ");
        let mut ascii = String::new();
        let mut changed = Vec::new();
        for k in 0..16u64 {
            if k == 8 {
                text.push(' ');
            }
            let a = at + k;
            let byte = a
                .checked_sub(self.memory.start)
                .and_then(|i| self.memory.bytes.get(i as usize).map(|b| (i as usize, *b)));
            match byte {
                Some((i, Some(b))) => {
                    if self.memory.changed.get(i).copied().unwrap_or(false) {
                        changed.push(text.len()..text.len() + 2);
                    }
                    text.push_str(&format!("{b:02x} "));
                    ascii.push(if b.is_ascii_graphic() || b == b' ' {
                        b as char
                    } else {
                        '.'
                    });
                }
                Some((_, None)) => {
                    text.push_str("?? ");
                    ascii.push('?');
                }
                None => {
                    text.push_str("   ");
                    ascii.push(' ');
                }
            }
        }
        text.push(' ');
        text.push_str(&ascii);
        (text, changed)
    }
}

impl Widget for MemoryGrid {
    fn style(&self) -> Style {
        Style {
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        let (_, n) = self.rows();
        (620.0, n.max(1) as f32 * MEMORY_ROW + 8.0)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let style = ui_style(12.0);
        if self.memory.bytes.is_empty() {
            let message = if self.memory.message.is_empty() {
                "Type an address or an expression above, then Enter"
            } else {
                &self.memory.message
            };
            let l = cx
                .text
                .shape_line(message, &[], theme::TEXT_MUTED.get(), &style, s);
            cx.text.paint_line(cx.scene, &l, (b.x + 10.0, b.y + 4.0));
            return;
        }
        let clip = cx.scene.current_clip().intersect(&b);
        let (_, n) = self.rows();
        let top = b.y + 4.0;
        let first = (((clip.y - top) / MEMORY_ROW).floor().max(0.0)) as usize;
        let last = ((((clip.y + clip.h) - top) / MEMORY_ROW).ceil().max(0.0) as usize).min(n);
        for r in first..last {
            let (text, changed) = self.row(r);
            let mono = |color: oxide_render::Color| SpanStyle {
                color,
                family: Some(theme::MONO_FONT),
                ..Default::default()
            };
            let mut spans = vec![
                (0..16, mono(theme::UI_TEXT_SECONDARY.get())),
                (16..text.len(), mono(theme::UI_TEXT.get())),
            ];
            spans.extend(
                changed
                    .into_iter()
                    .map(|c| (c, mono(theme::DEBUG_CHANGED.get()))),
            );
            let l = cx
                .text
                .shape_line_styled(&text, &spans, theme::UI_TEXT.get(), &style, s);
            let y =
                ((top + r as f32 * MEMORY_ROW + (MEMORY_ROW - l.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, &l, (b.x + 10.0, y));
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Table);
        cx.node.set_label("Memory");
    }

    oxide_ui::impl_as_any!();
}

/// The Variables menu's rows a key does in the tree (S14): ⌘C, F4 and
/// ⌘↓ (IntelliJ's EditSource keys), ⇧F4.
fn row_key(action: &Action) -> Option<usize> {
    if *action == actions::COPY {
        Some(ROW_COPY_VALUE)
    } else if *action == JUMP_TO_SOURCE || *action == actions::MOVE_TO_END_OF_DOCUMENT {
        Some(ROW_JUMP_SOURCE)
    } else if *action == JUMP_TO_TYPE_SOURCE {
        Some(ROW_JUMP_TYPE)
    } else {
        None
    }
}

/// A text field's keys, as requests: Enter and Escape (the watch field,
/// Evaluate Expression's).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoxKey {
    WatchEnter,
    /// An Evaluate window's field (S22), by its number.
    InspectEnter(u32),
    /// The Watches tab's field (S22).
    WatchEnter2,
    EvalEnter,
    EvalEscape,
    /// The console's input (S14): Enter, and ↑↓ through its history.
    ReplEnter,
    ReplUp,
    ReplDown,
    /// Tab: its completions asked for.
    ReplComplete,
    /// The Memory View's address field's Enter (S14).
    MemoryEnter,
}

/// Turns Enter and Escape in the field inside it into `BoxKey`s.
struct Keys {
    enter: BoxKey,
    /// ⌘Enter (S22: a code fragment's Evaluate, Enter making a new line).
    submit: Option<BoxKey>,
    escape: Option<BoxKey>,
    /// ↑ and ↓ (the console's history), and Tab (its completions).
    updown: Option<(BoxKey, BoxKey)>,
    tab: Option<BoxKey>,
    keys: Rc<RefCell<Vec<BoxKey>>>,
    style: Style,
}

impl Widget for Keys {
    fn style(&self) -> Style {
        self.style.clone()
    }

    fn draw(&mut self, _cx: &mut DrawCx) {}

    fn perform(&mut self, _cx: &mut EventCx, action: &Action) -> bool {
        let k = if *action == EVALUATE_FRAGMENT {
            self.submit
        } else if *action == actions::INSERT_NEWLINE {
            Some(self.enter)
        } else if *action == actions::CANCEL {
            self.escape
        } else if *action == actions::MOVE_UP {
            self.updown.map(|k| k.0)
        } else if *action == actions::MOVE_DOWN {
            self.updown.map(|k| k.1)
        } else if *action == actions::INSERT_TAB {
            self.tab
        } else {
            None
        };
        match k {
            Some(k) => {
                self.keys.borrow_mut().push(k);
                true
            }
            None => false,
        }
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::INSERT_NEWLINE
            || (*action == EVALUATE_FRAGMENT && self.submit.is_some())
            || (*action == actions::CANCEL && self.escape.is_some())
            || ((*action == actions::MOVE_UP || *action == actions::MOVE_DOWN)
                && self.updown.is_some())
            || (*action == actions::INSERT_TAB && self.tab.is_some())
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
    }

    oxide_ui::impl_as_any!();
}

/// The toolbar's buttons, as IntelliJ's New UI Debug window's
/// (`XDebugger.ToolWindow.TopToolbar3`, S14): Rerun and Stop; Resume,
/// Pause and the steps; View and Mute Breakpoints; then More (⋮) with
/// the rest (`TopToolbar3.Extra`).
const TOOLBAR: [(Request, &str); 10] = [
    (Request::Rerun, "Rerun  ⌘R"),
    (Request::Stop, "Stop  ⌘F2"),
    (Request::Resume, "Resume Program  ⌥⌘R"),
    (Request::Pause, "Pause Program"),
    (Request::StepOver, "Step Over  F8"),
    (Request::StepInto, "Step Into  F7"),
    (Request::StepOut, "Step Out  ⇧F8"),
    (Request::ShowBreakpoints, "View Breakpoints…  ⇧⌘F8"),
    (Request::Mute, "Mute Breakpoints"),
    (Request::More, "More"),
];
const TOOLBAR_GROUPS: [usize; 4] = [2, 5, 2, 1];
/// Mute Breakpoints' and More's places in it.
const MUTE_BUTTON: usize = 8;
const MORE_BUTTON: usize = 9;

/// The More menu's rows (IntelliJ's `TopToolbar3.Extra`, and its
/// settings' Unmute Breakpoints on Session Finish).
const MORE_RUN_TO_CURSOR: usize = 0;
const MORE_EXECUTION_POINT: usize = 1;
const MORE_EVALUATE: usize = 2;
const MORE_UNMUTE_ON_STOP: usize = 3;
const MORE_DISASSEMBLY: usize = 4;
/// Layout Settings' rows (S22): Frames, Separate Watches, Restore
/// Default Layout, then each view (from `MORE_VIEW`) and each toolbar
/// button (from `MORE_TOOL`).
const MORE_FRAMES: usize = 10;
const MORE_SEPARATE_WATCHES: usize = 11;
const MORE_RESTORE_LAYOUT: usize = 12;
const MORE_VIEW: usize = 100;
const MORE_TOOL: usize = 200;
#[cfg(test)]
pub const MORE_SEPARATE_WATCHES_FOR_TESTS: usize = MORE_SEPARATE_WATCHES;
#[cfg(test)]
pub const MORE_RESTORE_LAYOUT_FOR_TESTS: usize = MORE_RESTORE_LAYOUT;
#[cfg(test)]
pub const MORE_VIEW_FOR_TESTS: usize = MORE_VIEW;
#[cfg(test)]
pub const MORE_TOOL_FOR_TESTS: usize = MORE_TOOL;

/// The session's views, tabs at the toolbar's start (IntelliJ's Threads
/// & Variables and Console).
const VIEWS: [&str; 2] = ["Threads & Variables", "Console"];

/// A toolbar button's title without its keys ("Rerun  ⌘R": "Rerun").
fn tool_title(t: &str) -> &str {
    t.split("  ").next().unwrap_or(t).trim()
}

fn toolbar_icons() -> Vec<Icon> {
    use oxide_ui::icons as i;
    [
        i::run_rerun(),
        i::run_stop(),
        i::run_resume(),
        i::run_pause(),
        i::run_step_over(),
        i::run_step_into(),
        i::run_step_out(),
        i::run_view_breakpoints(),
        i::run_mute_breakpoints(),
        i::more_vertical(),
    ]
    .into_iter()
    .cloned()
    .collect()
}

#[derive(Clone, Copy)]
struct Ids {
    /// The window's content (what ⌘R reruns in).
    root: WidgetId,
    bar: WidgetId,
    toolbar: WidgetId,
    threads: WidgetId,
    frames: WidgetId,
    vars: WidgetId,
    watch: WidgetId,
    console: WidgetId,
    debugger: WidgetId,
    /// The debugger console's output and input (S14).
    repl: WidgetId,
    repl_field: WidgetId,
    /// The Memory View's box, address field and grid (S14).
    memory_box: WidgetId,
    memory_field: WidgetId,
    memory_grid: WidgetId,
    /// The Frames' side, and the watch field's row (S22: hidden as the
    /// layout says).
    frames_box: WidgetId,
    watch_row: WidgetId,
    /// The Watches tab (S22: Separate Watches): its box, field and tree.
    watches_box: WidgetId,
    watch2: WidgetId,
    watch_vars: WidgetId,
    /// Parallel Stacks (S22): its box and view.
    stacks_box: WidgetId,
    stacks: WidgetId,
}

/// Evaluate Expression's popup: its overlay, field and result tree.
struct EvalPopup {
    overlay: WidgetId,
    field: WidgetId,
    vars: WidgetId,
    /// Code fragment mode (S22): the field a small editor, its lines a
    /// fragment; and where the popup is (to open it again in the other
    /// mode).
    fragment: bool,
    anchor: Rect,
}

/// A hovered expression's value: its overlay and tree, and the editor and
/// word it's for.
struct HoverPopup {
    overlay: WidgetId,
    vars: WidgetId,
    pub editor: WidgetId,
    pub word: std::ops::Range<usize>,
    /// Quick Evaluate's (S19): not closed when the mouse moves on.
    pinned: bool,
}

/// The debugger: breakpoints, the session, the Debug window.
#[derive(Default)]
pub struct Debug {
    pub breakpoints: Breakpoints,
    /// The sessions, a tab each in the window's header (S14, IntelliJ's
    /// content tabs), and the one shown (the toolbar, keys and the
    /// editor's execution line act on it).
    pub sessions: Vec<Session>,
    pub current: usize,
    next_session: u64,
    /// Rerun's session: the next start of its configuration takes its tab
    /// (S14).
    rerun: Option<(u64, String)>,
    /// Mute Breakpoints (S14), as IntelliJ's `XDebugSessionData`: by
    /// configuration, so a rerun or the next session of it keeps it.
    muted: std::collections::HashSet<String>,
    /// "Unmute Breakpoints on Session Finish" (IntelliJ's
    /// `isUnmuteOnStop`, off unless chosen).
    pub unmute_on_stop: bool,
    /// The Debugger page's settings (S19).
    pub prefs: Prefs,
    /// The window's layout (S22), and a change made from its menus for
    /// the workbench to keep.
    pub layout: Layout,
    layout_changed: Option<Layout>,
    /// The toolbar buttons last hidden.
    shown_hidden_tools: Vec<String>,
    /// Every view the window could show now (the Layout menu's rows).
    all_views: Vec<String>,
    /// The Separate Watches the trees were last split for.
    split_shown: Option<bool>,
    /// Force Step Over or Force Run to Cursor under way (S19): only Run
    /// to Cursor's breakpoint is sent until the next stop.
    forcing: bool,
    /// Watched expressions (kept across sessions).
    pub watches: Vec<String>,
    requests: Requests,
    keys: Rc<RefCell<Vec<BoxKey>>>,
    ids: Rc<RefCell<Option<Ids>>>,
    /// The Debug window's tab: 0 the debugger, 1 the Console.
    tab: Rc<RefCell<usize>>,
    /// Console text already in the console editor.
    console_shown: usize,
    /// The Console should scroll to its end once laid out (text arrived,
    /// or the tab was shown).
    console_end: bool,
    /// The session whose console and trees the widgets hold, and the
    /// session tabs as last shown.
    shown_session: Option<u64>,
    shown_tabs: Vec<String>,
    /// A Variables row's menu (S14): asked for, and while open.
    row_menu_wanted: Option<(VarTree, usize, (f32, f32))>,
    /// The Frames' menu (S19): asked for at a point, and open.
    frames_menu_wanted: Option<(f32, f32)>,
    frames_menu: Option<(WidgetId, Rc<std::cell::Cell<Option<usize>>>)>,
    row_menu: Option<RowMenu>,
    /// Inspect windows (S14), the next one's number, and one to open.
    inspects: Vec<InspectWin>,
    next_inspect: u32,
    inspect_wanted: Option<u32>,
    /// Inline watches (S22, IntelliJ's Add Inline Watch): an expression
    /// shown at a line of a file while stopped, evaluated in the frame.
    pub inline_watches: Vec<InlineWatch>,
    /// Inspect windows that are Evaluate windows (S22): an expression
    /// field over the value.
    evaluating: std::collections::HashSet<u32>,
    /// Evaluate's other mode asked for (S22).
    eval_mode_wanted: bool,
    /// Evaluate windows whose Enter was pressed (S22).
    inspect_enters: Vec<u32>,
    /// The menu's New Watch (the watch field takes the focus), Set Value
    /// and Edit Watch (a row's editor, placed once the tree's drawn).
    focus_watch: bool,
    edit_wanted: Option<(EditKind, usize)>,
    /// Inspect windows closed by ⌘W or Escape.
    inspect_closes: Rc<RefCell<Vec<u32>>>,
    /// The console (S14): its text already in its view, whether to scroll
    /// to its end, what was entered (↑↓ go through it, newest last, and
    /// where they are), the completions its field offers, and the views'
    /// titles as last shown.
    repl_shown: usize,
    /// The console as styled text (S25), its pieces written so far, the
    /// filter they were written with, and the links' resolver.
    repl_doc: Rc<RefCell<crate::console::ConsoleDoc>>,
    repl_logged: usize,
    repl_level: u8,
    repl_end: bool,
    history: Vec<String>,
    history_at: Option<usize>,
    repl_completions: Rc<RefCell<Vec<(String, String)>>>,
    /// Tab asked for them and nothing's been typed since.
    completions_armed: Rc<std::cell::Cell<bool>>,
    shown_views: Vec<String>,
    /// The Disassembly view (S14), and the instruction breakpoints'
    /// addresses (sent to every session that takes them).
    disasm: Option<DisasmView>,
    /// The session a view asked for follows (until it's made).
    disasm_for: Option<u64>,
    address_breakpoints: Vec<u64>,
    /// The toolbar's More menu: asked for, and while open its overlay and
    /// the row chosen.
    more_wanted: bool,
    more_menu: Option<(WidgetId, Rc<std::cell::Cell<Option<usize>>>)>,
    /// The toolbar's buttons as last enabled, and the threads shown.
    shown_tools: Vec<bool>,
    shown_threads: Vec<String>,
    eval: Option<EvalPopup>,
    /// Set Value's or Edit Watch's editor: its overlay, what it edits, the
    /// row, and how it ended (D-476, S14).
    editing: Option<(WidgetId, EditKind, usize, EditOutcome)>,
    hover: Option<HoverPopup>,
    /// The empty state (D-239), and its links clicked.
    empty: Rc<RefCell<Option<WidgetId>>>,
    empty_links: Rc<RefCell<Vec<EmptyLink>>>,
    /// The header's Debugger and Console tabs (hidden while empty).
    title_tabs: Rc<RefCell<Option<WidgetId>>>,
}

/// How much the Memory View reads at once, and how far Earlier and Later
/// move it (S14).
const MEMORY_WINDOW: i64 = 4096;
const MEMORY_PAGE: i64 = 2048;

/// The Memory View's memory (S14): where it's looking (a memory reference
/// and the window's offset from it), the bytes there from their address
/// (`None`: unreadable), those that changed since the last read, why it
/// shows none, and whether the window's yet to take them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    reference: String,
    offset: i64,
    pub start: u64,
    pub bytes: Vec<Option<u8>>,
    pub changed: Vec<bool>,
    pub message: String,
    fresh: bool,
}

/// The Disassembly view (S14): its tab's widget and its editor, the
/// session it follows, each line's address (a function's header line
/// none), and the instruction the selected frame is at.
struct DisasmView {
    container: WidgetId,
    editor: WidgetId,
    session: u64,
    lines: Vec<Option<u64>>,
    ip: Option<u64>,
}

/// The Disassembly view's text: a line per instruction, `0x…  text`,
/// under a line naming its function where that changes; and each line's
/// address.
pub fn disassembly_text(instructions: &[protocol::Instruction]) -> (String, Vec<Option<u64>>) {
    let mut text = String::new();
    let mut lines = Vec::new();
    let mut function: Option<&str> = None;
    for i in instructions {
        if i.symbol.as_deref() != function {
            function = i.symbol.as_deref();
            if let Some(f) = function {
                text.push_str(&format!("{f}:\n"));
                lines.push(None);
            }
        }
        text.push_str(&format!("    0x{:x}  {}\n", i.address, i.text));
        lines.push(Some(i.address));
    }
    (text, lines)
}

/// What a row's editor changes: a value (Set Value) or a watch's
/// expression (Edit Watch).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    Value,
    Watch,
}

/// A Variables row's open menu: its overlay, the row chosen, the tree and
/// row it's for, and the Inspect window it's in (none: the IDE's).
struct RowMenu {
    overlay: WidgetId,
    chosen: Rc<std::cell::Cell<Option<usize>>>,
    tree: VarTree,
    row: usize,
    win: Option<oxide_ui::kit::WinId>,
}

/// An Inspect window (IntelliJ's `XInspectDialog`, S14): its number (its
/// tree's), the window and its tree's widget.
struct InspectWin {
    n: u32,
    win: oxide_ui::kit::WinId,
    vars: WidgetId,
    /// An Evaluate window's expression field (S22).
    field: Option<WidgetId>,
    /// The session whose value it shows.
    session: u64,
}

/// An Inspect window's root: its background; ⌘W and Escape close it.
struct InspectRoot {
    n: u32,
    title: String,
    closes: Rc<RefCell<Vec<u32>>>,
}

impl Widget for InspectRoot {
    fn style(&self) -> Style {
        Style {
            flex_direction: FlexDirection::Column,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::percent(1.0),
            },
            padding: oxide_ui::kit::taffy::Rect {
                left: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                right: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                top: oxide_ui::kit::taffy::LengthPercentage::length(INSPECT_TITLE_BAR),
                bottom: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
            },
            ..Default::default()
        }
    }

    /// Its background, and its title centred in the title bar (the
    /// system's buttons on its left).
    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        cx.scene.quad(Quad::fill(b, theme::DIALOG.get()));
        let style = oxide_render::TextStyle {
            weight: 600.0,
            ..ui_style(13.0)
        };
        let l = cx
            .text
            .shape_line(&self.title, &[], theme::UI_TEXT.get(), &style, s);
        let x = (b.x + (b.w - l.width / s) / 2.0).max(b.x + 80.0);
        let y = ((b.y + (INSPECT_TITLE_BAR - l.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, &l, (x, y));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        // The title bar moves the window.
        if let Event::MouseDown { pos, .. } = event
            && pos.1 < cx.bounds().y + INSPECT_TITLE_BAR
        {
            if let Some(w) = cx.window() {
                let _ = w.drag_window();
            }
            return true;
        }
        false
    }

    fn perform(&mut self, _cx: &mut EventCx, action: &Action) -> bool {
        if *action == actions::CANCEL || action.0.as_ref() == "editor.closeTab" {
            self.closes.borrow_mut().push(self.n);
            return true;
        }
        false
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::CANCEL || action.0.as_ref() == "editor.closeTab"
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Window);
    }

    oxide_ui::impl_as_any!();
}

/// An Inspect window's title bar height (the system's buttons in it).
const INSPECT_TITLE_BAR: f32 = 28.0;

/// A link in the Run or Debug window's empty state (D-239, D-452).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmptyLink {
    /// "run configuration": the Run… or Debug… chooser (⌃⌥R, ⌃⌥D).
    Choose,
    /// The help link: OxIDE's documentation on running or debugging.
    Help,
}

/// What a Run or Debug window's empty state says (D-452): its verb
/// ("run", "debug"), the context menu's item, the chooser's keys and the
/// help link's title.
pub(crate) struct StartHints {
    pub verb: &'static str,
    pub menu_item: &'static str,
    pub keys: &'static str,
    pub help: &'static str,
}

/// The Debug window's.
const DEBUG_HINTS: StartHints = StartHints {
    verb: "debug",
    menu_item: "Debug",
    keys: "⌃⌥D",
    help: "Debugging code",
};

/// The empty state's lines and links (D-239, D-452), as IntelliJ's: how
/// to start a run or a debugging session.
pub(crate) fn empty_state(
    tree: &mut WidgetTree,
    hints: &StartHints,
    links: &Rc<RefCell<Vec<EmptyLink>>>,
) -> WidgetId {
    use oxide_ui::kit::widgets::{Label, Link};
    let muted = theme::UI_TEXT_SECONDARY;
    let column = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Column,
        gap: oxide_ui::kit::taffy::Size {
            width: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
            height: oxide_ui::kit::taffy::LengthPercentage::length(7.0),
        },
        ..Default::default()
    }));
    let row = |tree: &mut WidgetTree| {
        tree.add_child(
            column,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                ..Default::default()
            }),
        )
    };
    tree.add_child(
        column,
        Label::new(format!(
            "To {} your code, do one of the following:",
            hints.verb
        ))
        .color(muted),
    );
    tree.add_child(
        column,
        Label::new("— Click the Run icon in the editor gutter").color(muted),
    );
    tree.add_child(
        column,
        Label::new(format!(
            "— Select \"{}\" in the editor context menu",
            hints.menu_item
        ))
        .color(muted),
    );
    let launch = row(tree);
    tree.add_child(launch, Label::new("— Launch a ").color(muted));
    let l = links.clone();
    tree.add_child(
        launch,
        Link::new("run configuration").on_click(move |_| l.borrow_mut().push(EmptyLink::Choose)),
    );
    tree.add_child(
        launch,
        Label::new(format!(" ({})", hints.keys)).color(muted),
    );
    let help = row(tree);
    if let Some(p) = tree.get_mut_quiet::<Panel>(help) {
        p.style.margin.top = LengthPercentageAuto::length(16.0);
    }
    let l = links.clone();
    tree.add_child(
        help,
        Link::new(hints.help)
            .icon(oxide_ui::icons::help())
            .on_click(move |_| l.borrow_mut().push(EmptyLink::Help)),
    );
    column
}

impl Debug {
    /// The Debug tool window (bottom, ⌘5).
    pub fn tool_window(&self) -> ToolWindow {
        let (requests, ids, tab) = (self.requests.clone(), self.ids.clone(), self.tab.clone());
        let keys = self.keys.clone();
        let bar_cell = self.title_tabs.clone();
        let (empty_cell, empty_links) = (self.empty.clone(), self.empty_links.clone());
        let tab_for_bar = tab.clone();
        let session_requests = self.requests.clone();
        let completions = self.repl_completions.clone();
        let completions_armed = self.completions_armed.clone();
        let repl_doc = self.repl_doc.clone();
        ToolWindow {
            controls: crate::Controls::default(),
            id: "debug".into(),
            title: "Debug".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_debug().clone()),
            stripe_label: "Db".into(),
            keys: Some("cmd+5".into()),
            open: false,
            title_widget: None,
            // The sessions, a tab each (S14), as the Run window's runs.
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let (sel, close) = (session_requests.clone(), session_requests.clone());
                let bar = tree.add(
                    TabBar::new()
                        .inline()
                        .small()
                        .on_select(move |_, i| sel.borrow_mut().push(Request::SelectSession(i)))
                        .on_close(move |_, i| close.borrow_mut().push(Request::CloseSession(i))),
                );
                *bar_cell.borrow_mut() = Some(bar);
                bar
            })),
            content: Box::new(move |tree: &mut WidgetTree, _| {
                let fill = |grow: f32, dir: FlexDirection| Style {
                    flex_direction: dir,
                    flex_grow: grow,
                    flex_basis: Dimension::length(0.0),
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                };
                let col = tree.add(Panel::new(Style {
                    flex_direction: FlexDirection::Column,
                    flex_grow: 1.0,
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::percent(1.0),
                        height: Dimension::auto(),
                    },
                    min_size: oxide_ui::kit::taffy::Size {
                        width: LengthPercentageAuto::length(0.0),
                        height: LengthPercentageAuto::length(0.0),
                    },
                    ..Default::default()
                }));
                let r = requests.clone();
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
                        .background(theme::SHELL),
                    );
                };
                // The toolbar (D-179), between hairlines as the Run window's.
                hairline(tree, col, false);
                let pad = |v: f32| oxide_ui::kit::taffy::LengthPercentage::length(v);
                let bar_row = tree.add_child(
                    col,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                        gap: oxide_ui::kit::taffy::Size {
                            width: pad(10.0),
                            height: pad(0.0),
                        },
                        padding: oxide_ui::kit::taffy::Rect {
                            left: pad(6.0),
                            right: pad(6.0),
                            top: pad(2.0),
                            bottom: pad(2.0),
                        },
                        ..Default::default()
                    }),
                );
                // The session's views (IntelliJ's Threads & Variables,
                // Console), then its toolbar.
                let t = tab_for_bar.clone();
                let rv = r.clone();
                let views = tree.add_child(
                    bar_row,
                    TabBar::new()
                        .inline()
                        .small()
                        .on_select(move |_, i| *t.borrow_mut() = i)
                        // A tab dragged to another place (S22): the
                        // layout's order.
                        .on_reorder(move |_, a, b| rv.borrow_mut().push(Request::MoveView(a, b))),
                );
                if let Some(b) = tree.get_mut_quiet::<TabBar>(views) {
                    b.set_tabs(
                        VIEWS
                            .iter()
                            .map(|v| TabItem {
                                title: (*v).into(),
                                ..Default::default()
                            })
                            .collect(),
                        Some(0),
                    );
                }
                let rt = r.clone();
                let toolbar = tree.add_child(
                    bar_row,
                    IconBar::new(
                        toolbar_icons()
                            .into_iter()
                            .zip(TOOLBAR.iter().map(|(_, t)| t.to_string()))
                            .collect(),
                    )
                    .groups(&TOOLBAR_GROUPS)
                    .on_click(move |_, i| {
                        if let Some((req, _)) = TOOLBAR.get(i) {
                            rt.borrow_mut().push(req.clone());
                        }
                    }),
                );
                hairline(tree, col, false);
                let debugger = tree.add_child(col, Panel::new(fill(1.0, FlexDirection::Row)));
                // Frames, under the thread picker.
                let left = tree.add_child(debugger, Panel::new(fill(1.0, FlexDirection::Column)));
                let picker_row = tree.add_child(
                    left,
                    Panel::new(Style {
                        flex_shrink: 0.0,
                        flex_direction: FlexDirection::Column,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: pad(6.0),
                            right: pad(6.0),
                            top: pad(4.0),
                            bottom: pad(4.0),
                        },
                        ..Default::default()
                    }),
                );
                let rp = r.clone();
                let threads = tree.add_child(
                    picker_row,
                    PopUpButton::new(vec!["No threads".into()], 0)
                        .on_change(move |_, i| rp.borrow_mut().push(Request::Thread(i))),
                );
                let (_, doc) = scroll_view(tree, left, Style::default());
                let frames = tree.add_child(
                    doc,
                    Frames {
                        frames: Vec::new(),
                        selected: 0,
                        top: 0.0,
                        requests: r.clone(),
                    },
                );
                hairline(tree, debugger, true);
                // Variables, under the watch field.
                let right = tree.add_child(debugger, Panel::new(fill(2.0, FlexDirection::Column)));
                let watch_row = tree.add_child(
                    right,
                    Keys {
                        enter: BoxKey::WatchEnter,
                        submit: None,
                        escape: None,
                        updown: None,
                        tab: None,
                        keys: keys.clone(),
                        style: Style {
                            flex_shrink: 0.0,
                            flex_direction: FlexDirection::Column,
                            padding: oxide_ui::kit::taffy::Rect {
                                left: pad(6.0),
                                right: pad(6.0),
                                top: pad(4.0),
                                bottom: pad(4.0),
                            },
                            ..Default::default()
                        },
                    },
                );
                let watch = tree.add_child(
                    watch_row,
                    TextField::new("Add a watch: an expression, then Enter"),
                );
                let (_, doc) = scroll_view(tree, right, Style::default());
                let vars = tree.add_child(
                    doc,
                    Vars {
                        tree: VarTree::Frame,
                        offset: 0,
                        value_x: Default::default(),
                        watches: 0,
                        rows: Vec::new(),
                        selected: None,
                        message: "Variables appear here when the program stops".into(),
                        requests: r.clone(),
                    },
                );
                // The Watches tab (S22): a field over the watches alone,
                // shown with Separate Watches.
                let watches_box = tree.add_child(col, Panel::new(fill(1.0, FlexDirection::Column)));
                let watch2_row = tree.add_child(
                    watches_box,
                    Keys {
                        enter: BoxKey::WatchEnter2,
                        submit: None,
                        escape: None,
                        updown: None,
                        tab: None,
                        keys: keys.clone(),
                        style: Style {
                            flex_shrink: 0.0,
                            flex_direction: FlexDirection::Column,
                            padding: oxide_ui::kit::taffy::Rect {
                                left: pad(6.0),
                                right: pad(6.0),
                                top: pad(4.0),
                                bottom: pad(4.0),
                            },
                            ..Default::default()
                        },
                    },
                );
                let watch2 = tree.add_child(
                    watch2_row,
                    TextField::new("Add a watch: an expression, then Enter"),
                );
                let (_, wdoc) = scroll_view(tree, watches_box, Style::default());
                let watch_vars = tree.add_child(
                    wdoc,
                    Vars {
                        tree: VarTree::Frame,
                        offset: 0,
                        value_x: Default::default(),
                        watches: 0,
                        rows: Vec::new(),
                        selected: None,
                        message: "Watches appear here when the program stops".into(),
                        requests: r.clone(),
                    },
                );
                tree.set_hidden(watches_box, true);
                // Parallel Stacks (S22): every thread's stack as one graph,
                // scrolling both ways.
                let stacks_box = tree.add_child(col, Panel::new(fill(1.0, FlexDirection::Column)));
                let (_, sdoc) = scroll_view(tree, stacks_box, Style::default());
                let stacks = tree.add_child(
                    sdoc,
                    ParallelStacks {
                        boxes: Vec::new(),
                        names: HashMap::new(),
                        lens: HashMap::new(),
                        current: None,
                        requests: r.clone(),
                        rects: Vec::new(),
                    },
                );
                tree.set_hidden(stacks_box, true);
                let console_box = tree.add_child(col, Panel::new(fill(1.0, FlexDirection::Column)));
                let mut console = EditorView::new("", None, Box::new(|_| Vec::new()))
                    .plain("")
                    .read_only()
                    .no_scroll_past_end();
                console.set_minimap(false);
                let console_view = tree.add_child(console_box, console);
                tree.set_hidden(console_box, true);
                // The debugger console (S14): its output over its input.
                let repl_box = tree.add_child(col, Panel::new(fill(1.0, FlexDirection::Column)));
                // Styled as the Run window's console: colours, error red,
                // `file:line` links (S25).
                let styles = Rc::new(crate::console::ConsoleStyles::new(
                    repl_doc.clone(),
                    PathBuf::new(),
                ));
                let repl_view = crate::run::console_editor(tree, repl_box, styles);
                let input_row = tree.add_child(
                    repl_box,
                    Keys {
                        enter: BoxKey::ReplEnter,
                        submit: None,
                        escape: None,
                        updown: Some((BoxKey::ReplUp, BoxKey::ReplDown)),
                        tab: Some(BoxKey::ReplComplete),
                        keys: keys.clone(),
                        style: Style {
                            flex_shrink: 0.0,
                            flex_direction: FlexDirection::Column,
                            padding: oxide_ui::kit::taffy::Rect {
                                left: pad(6.0),
                                right: pad(6.0),
                                top: pad(4.0),
                                bottom: pad(4.0),
                            },
                            ..Default::default()
                        },
                    },
                );
                let (typed, offered, armed) = (
                    requests.clone(),
                    completions.clone(),
                    completions_armed.clone(),
                );
                let repl_field = tree.add_child(
                    input_row,
                    TextField::new("A command or an expression, then Enter")
                        .on_change(move |_, t| {
                            typed.borrow_mut().push(Request::ReplTyped(t.to_string()))
                        })
                        // Only what Tab asked for (S14): offered as you type,
                        // a list would take the Enter that runs the line.
                        .completions(Rc::new(move |prefix: &str| {
                            if !armed.get() {
                                return Vec::new();
                            }
                            offered
                                .borrow()
                                .iter()
                                .filter(|(label, _)| label.starts_with(prefix))
                                .take(100)
                                .map(|(label, insert)| oxide_ui::kit::widgets::Completion {
                                    item: oxide_ui::kit::widgets::PopupItem {
                                        label: label.clone(),
                                        ..Default::default()
                                    },
                                    insert: insert.clone(),
                                    on_pick: None,
                                })
                                .collect()
                        })),
                );
                tree.set_hidden(repl_box, true);
                // The Memory View (S14): an address field and Earlier and
                // Later over the grid.
                let memory_box = tree.add_child(col, Panel::new(fill(1.0, FlexDirection::Column)));
                let memory_row = tree.add_child(
                    memory_box,
                    Keys {
                        enter: BoxKey::MemoryEnter,
                        submit: None,
                        escape: None,
                        updown: None,
                        tab: None,
                        keys: keys.clone(),
                        style: Style {
                            flex_shrink: 0.0,
                            flex_direction: FlexDirection::Row,
                            align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
                            gap: oxide_ui::kit::taffy::Size {
                                width: pad(6.0),
                                height: pad(0.0),
                            },
                            padding: oxide_ui::kit::taffy::Rect {
                                left: pad(6.0),
                                right: pad(6.0),
                                top: pad(4.0),
                                bottom: pad(4.0),
                            },
                            ..Default::default()
                        },
                    },
                );
                let memory_field = tree.add_child(
                    memory_row,
                    TextField::new("An address or an expression, then Enter").width(360.0),
                );
                let rm = requests.clone();
                tree.add_child(
                    memory_row,
                    IconBar::new(vec![
                        (oxide_ui::icons::chevron_up().clone(), "Earlier".into()),
                        (oxide_ui::icons::chevron_down().clone(), "Later".into()),
                    ])
                    .on_click(move |_, i| {
                        rm.borrow_mut()
                            .push(Request::MemoryPage(if i == 0 { -1 } else { 1 }))
                    }),
                );
                hairline(tree, memory_box, false);
                let (_, doc) = scroll_view(tree, memory_box, Style::default());
                let memory_grid = tree.add_child(
                    doc,
                    MemoryGrid {
                        memory: Memory::default(),
                    },
                );
                tree.set_hidden(memory_box, true);
                *ids.borrow_mut() = Some(Ids {
                    root: col,
                    bar: views,
                    toolbar,
                    threads,
                    frames,
                    vars,
                    watch,
                    console: console_view,
                    debugger,
                    repl: repl_view,
                    repl_field,
                    memory_box,
                    memory_field,
                    memory_grid,
                    frames_box: left,
                    watch_row,
                    watches_box,
                    watch2,
                    watch_vars,
                    stacks_box,
                    stacks,
                });
                // Nothing to debug yet: how to start (D-239).
                let content = empty_state(tree, &DEBUG_HINTS, &empty_links);
                *empty_cell.borrow_mut() = Some(crate::empty_state(tree, col, content));
                // The console's box is the console view's parent.
                col
            }),
        }
    }

    // ── Starting ────────────────────────────────────────────────────────

    /// Debug `plan` with `adapter`: build on a worker, then launch. In a
    /// tab of its own (S14), or in the tab of a session it takes the place
    /// of (see [`place`](Self::place)).
    pub fn start(&mut self, plan: DebugPlan, adapter: AdapterSpec, waker: &Waker, parallel: bool) {
        self.next_session += 1;
        let mut s = Session::new(self.next_session, plan.name.clone(), adapter);
        s.hex = self.prefs.hex;
        s.reload = plan.reload.clone();
        let (tx, rx) = channel();
        let w = waker.clone();
        let build = plan.build.clone();
        let launch = plan.launch;
        s.say(&match &build {
            Some(b) => format!("{} {}", b.program, b.args.join(" ")),
            None => "Starting…".into(),
        });
        if let (Some(b), Some(ready)) = (&build, plan.waits) {
            match start_host(b, ready, launch, &tx, waker) {
                Ok(child) => s.host = Some(child),
                Err(e) => {
                    let _ = tx.send(BuildMsg::Done(Err(e)));
                }
            }
            s.build = Some(rx);
            self.place(s, parallel);
            return;
        }
        std::thread::Builder::new()
            .name("debug-build".into())
            .spawn(move || {
                let stdout = match build {
                    Some(b) => {
                        use std::io::BufRead;
                        let child = std::process::Command::new(&b.program)
                            .args(&b.args)
                            .envs(b.env.iter().cloned())
                            .current_dir(&b.cwd)
                            .stdout(std::process::Stdio::piped())
                            .stderr(std::process::Stdio::piped())
                            .spawn();
                        let mut child = match child {
                            Ok(c) => c,
                            Err(e) => {
                                let _ = tx.send(BuildMsg::Done(Err(format!(
                                    "Can't run {}: {e}",
                                    b.program
                                ))));
                                w.wake();
                                return;
                            }
                        };
                        let out = child.stdout.take().expect("piped");
                        let reader = std::thread::spawn(move || {
                            let mut s = String::new();
                            let _ = std::io::Read::read_to_string(
                                &mut std::io::BufReader::new(out),
                                &mut s,
                            );
                            s
                        });
                        if let Some(err) = child.stderr.take() {
                            for line in std::io::BufReader::new(err).lines().map_while(Result::ok) {
                                let _ = tx.send(BuildMsg::Line(line));
                                w.wake();
                            }
                        }
                        let ok = child.wait().map(|s| s.success()).unwrap_or(false);
                        let stdout = reader.join().unwrap_or_default();
                        if !ok {
                            let _ = tx.send(BuildMsg::Done(Err("The build failed".into())));
                            w.wake();
                            return;
                        }
                        stdout
                    }
                    None => String::new(),
                };
                let _ = tx.send(BuildMsg::Done(launch(&stdout)));
                w.wake();
            })
            .expect("spawn debug-build");
        s.build = Some(rx);
        self.place(s, parallel);
    }

    /// A new session's tab, as IntelliJ's `RunContentManager` picks one:
    /// Rerun's session's; else, unless the configuration may run in
    /// parallel, a session of the same configuration's (stopped first);
    /// else an ended one's of it; else a new tab. It's shown.
    fn place(&mut self, mut s: Session, parallel: bool) {
        // The inline watches (S22), for it to evaluate.
        s.inline_exprs = self.inline_watches.iter().map(|w| w.expr.clone()).collect();
        let rerun = self.rerun.take_if(|(_, name)| *name == s.name);
        let at = rerun
            .and_then(|(id, _)| self.sessions.iter().position(|x| x.id == id))
            .or_else(|| {
                self.sessions
                    .iter()
                    .position(|x| x.name == s.name && (!parallel || x.phase == Phase::Ended))
            });
        match at {
            Some(i) => {
                end_session(&mut self.sessions[i]);
                self.sessions[i] = s;
                self.current = i;
            }
            None => {
                self.sessions.push(s);
                self.current = self.sessions.len() - 1;
            }
        }
    }

    /// The session shown (the toolbar's, the keys').
    /// The current session's Evaluate answers so far (S26).
    pub fn eval_count(&self) -> u64 {
        self.session().map_or(0, |s| s.eval_answers)
    }

    pub fn session(&self) -> Option<&Session> {
        self.sessions.get(self.current)
    }

    /// Is `w` in the Debug window?
    pub fn contains(&self, tree: &WidgetTree, w: WidgetId) -> bool {
        self.ids
            .borrow()
            .is_some_and(|ids| tree.is_descendant_or_self(w, ids.root))
    }

    /// The editor's marks for `path`: muted ones grey while the shown
    /// session's breakpoints are muted (S14).
    pub fn marks(&self, path: &Path) -> Vec<BreakpointMark> {
        let mut marks = self.breakpoints.marks(path);
        if self.muted() {
            for m in &mut marks {
                m.kind = if m.kind == BreakpointKind::Disabled {
                    BreakpointKind::MutedDisabled
                } else {
                    BreakpointKind::Muted
                };
            }
        }
        marks
    }

    /// Is this configuration being debugged (D-641)?
    pub fn is_debugging(&self, name: &str) -> bool {
        self.sessions
            .iter()
            .any(|s| s.name == name && s.phase != Phase::Ended)
    }

    /// Stop the session shown (the adapter ends the program).
    pub fn stop(&mut self) {
        if let Some(s) = self.sessions.get_mut(self.current) {
            end_session(s);
        }
        self.session_ended(self.current);
    }

    /// Stop every session (OxIDE quits).
    pub fn stop_all(&mut self) {
        for s in &mut self.sessions {
            end_session(s);
        }
    }

    /// A session ended: Unmute Breakpoints on Session Finish unmutes its
    /// configuration.
    fn session_ended(&mut self, i: usize) {
        if self.unmute_on_stop
            && let Some(s) = self.sessions.get(i)
        {
            self.muted.remove(&s.name);
        }
    }

    /// Any session's program is going (Stop's enabled).
    pub fn running(&self) -> bool {
        self.sessions.iter().any(|s| s.phase != Phase::Ended)
    }

    /// The session shown is stopped.
    pub fn stopped(&self) -> bool {
        self.session().is_some_and(|s| s.phase == Phase::Stopped)
    }

    /// The session shown is running (Pause's enabled).
    pub fn going(&self) -> bool {
        self.session().is_some_and(|s| s.phase == Phase::Running)
    }

    /// Are the shown session's breakpoints muted (S14)?
    pub fn muted(&self) -> bool {
        self.session().is_some_and(|s| self.muted.contains(&s.name))
    }

    /// Mute or unmute the shown session's breakpoints: none sent while
    /// muted, as IntelliJ's `XDebugSessionBreakpointManager` unregisters
    /// them all; all sent again after.
    pub fn set_muted(&mut self, on: bool) {
        let Some(name) = self.session().map(|s| s.name.clone()) else {
            return;
        };
        if on {
            self.muted.insert(name);
        } else {
            self.muted.remove(&name);
        }
        let i = self.current;
        self.send_all_breakpoints(i);
        self.send_address_breakpoints();
    }

    /// Session `i`'s instruction breakpoints (none while muted), for
    /// `setInstructionBreakpoints`.
    fn address_breakpoints_for(&self, s: &Session) -> Option<Value> {
        s.can_break_at_addresses.then(|| {
            let muted = self.muted.contains(&s.name);
            let list: Vec<Value> = self
                .address_breakpoints
                .iter()
                .filter(|_| !muted)
                .map(|a| json!({ "instructionReference": format!("0x{a:x}") }))
                .collect();
            json!({ "breakpoints": list })
        })
    }

    /// Send every session that takes them the instruction breakpoints.
    fn send_address_breakpoints(&mut self) {
        for i in 0..self.sessions.len() {
            let s = &self.sessions[i];
            if !matches!(s.phase, Phase::Running | Phase::Stopped) {
                continue;
            }
            if let Some(args) = self.address_breakpoints_for(s) {
                self.sessions[i].send("setInstructionBreakpoints", args, Pending::Other);
            }
        }
    }

    /// Send session `i` every file's breakpoints and the exception
    /// breakpoints again (none while it's muted).
    fn send_all_breakpoints(&mut self, i: usize) {
        let Some(s) = self.sessions.get(i) else {
            return;
        };
        if !matches!(s.phase, Phase::Running | Phase::Stopped) {
            return;
        }
        let muted = self.muted.contains(&s.name);
        let (sources, exceptions) = self.breakpoint_sets(s, muted);
        let s = &mut self.sessions[i];
        for (p, ids, bps) in sources {
            s.send(
                "setBreakpoints",
                protocol::set_breakpoints(&p, &bps),
                Pending::SetBreakpoints(ids),
            );
        }
        if let Some((filters, functions)) = exceptions {
            s.send(
                "setExceptionBreakpoints",
                json!({ "filters": filters }),
                Pending::Other,
            );
            s.send(
                "setFunctionBreakpoints",
                Breakpoints::function_breakpoints_args(&functions),
                Pending::Other,
            );
        }
    }

    /// What a session is sent: every file's breakpoints (empty lists while
    /// `muted`), and its adapter's exception filters and functions.
    #[allow(clippy::type_complexity)]
    fn breakpoint_sets(
        &self,
        s: &Session,
        muted: bool,
    ) -> (
        Vec<(PathBuf, Vec<u64>, Vec<SourceBreakpoint>)>,
        Option<(Vec<String>, Vec<String>)>,
    ) {
        let sources = self
            .breakpoints
            .files()
            .into_iter()
            .flat_map(|p| self.breakpoints.sets_for(&p))
            .map(|(p, ids, bps)| {
                if muted {
                    (p, Vec::new(), Vec::new())
                } else if self.forcing {
                    // A forced step (S19): Run to Cursor's alone.
                    let (ids, bps): (Vec<u64>, Vec<SourceBreakpoint>) = ids
                        .into_iter()
                        .zip(bps)
                        .filter(|(id, _)| {
                            self.breakpoints
                                .list
                                .iter()
                                .any(|b| b.id == *id && b.temporary)
                        })
                        .unzip();
                    (p, ids, bps)
                } else {
                    (p, ids, bps)
                }
            })
            .collect();
        let exceptions = s.adapter.offers_exceptions.then(|| {
            if muted {
                (Vec::new(), Vec::new())
            } else {
                (
                    self.breakpoints.exception_filters(s.adapter.adapter_id),
                    self.breakpoints.function_breakpoints(s.adapter.adapter_id),
                )
            }
        });
        (sources, exceptions)
    }

    /// Resume, pause or step the stopped (or running) program.
    pub fn act(&mut self, req: Request) -> Vec<Effect> {
        let mut out = Vec::new();
        // The debugger's, not the shown session's.
        match req {
            Request::Rerun => {
                if let Some(s) = self.session() {
                    let (id, name) = (s.id, s.name.clone());
                    self.rerun = Some((id, name.clone()));
                    out.push(Effect::Rerun(name));
                }
                return out;
            }
            Request::Mute => {
                let on = !self.muted();
                self.set_muted(on);
                return out;
            }
            Request::More => {
                self.more_wanted = true;
                return out;
            }
            // Evaluate's other mode (S22): opened again in it.
            Request::EvalMode => {
                self.eval_mode_wanted = true;
                return out;
            }
            // Evaluate in a window of its own (S22): an Inspect window of
            // the expression, with a field to change it.
            Request::EvaluateInWindow(expr) => {
                let expr = expr.trim().to_string();
                if expr.is_empty() {
                    return out;
                }
                self.next_inspect += 1;
                let n = self.next_inspect;
                let Some(s) = self.sessions.get_mut(self.current) else {
                    return out;
                };
                s.inspect.insert(
                    n,
                    vec![VarRow::top(Variable {
                        name: expr.clone(),
                        value: "…".into(),
                        evaluate_name: Some(expr.clone()),
                        ..Default::default()
                    })],
                );
                if s.phase == Phase::Stopped {
                    let (id, r) = (s.frame_id(), s.refresh);
                    s.send(
                        "evaluate",
                        protocol::evaluate(&expr, id, protocol::EvalContext::Watch),
                        Pending::InspectEval(n, r),
                    );
                }
                self.evaluating.insert(n);
                self.inspect_wanted = Some(n);
                return out;
            }
            // The shown views' new order, kept (S22).
            Request::MoveView(a, b) => {
                let mut order = self.shown_views.clone();
                if a < order.len() && b < order.len() {
                    let v = order.remove(a);
                    order.insert(b, v);
                    self.layout.view_order = order;
                    self.layout_changed = Some(self.layout.clone());
                    *self.tab.borrow_mut() = b;
                }
                return out;
            }
            Request::MoreChosen(i) => {
                return match i {
                    MORE_RUN_TO_CURSOR => self.act(Request::RunToCursor),
                    MORE_EXECUTION_POINT => self.act(Request::ShowExecutionPoint),
                    MORE_EVALUATE => self.act(Request::ShowEvaluate),
                    MORE_DISASSEMBLY => self.act(Request::ShowDisassembly),
                    MORE_UNMUTE_ON_STOP => {
                        self.unmute_on_stop = !self.unmute_on_stop;
                        out
                    }
                    // Layout Settings (S22).
                    MORE_FRAMES => {
                        self.layout.hide_frames = !self.layout.hide_frames;
                        self.layout_changed = Some(self.layout.clone());
                        out
                    }
                    MORE_SEPARATE_WATCHES => {
                        self.layout.separate_watches = !self.layout.separate_watches;
                        self.layout_changed = Some(self.layout.clone());
                        out
                    }
                    MORE_RESTORE_LAYOUT => {
                        self.layout = Layout::default();
                        self.layout_changed = Some(self.layout.clone());
                        out
                    }
                    i if (MORE_VIEW..MORE_TOOL).contains(&i) => {
                        if let Some(t) = self.all_views.get(i - MORE_VIEW).cloned() {
                            let h = &mut self.layout.hidden_views;
                            if h.contains(&t) {
                                h.retain(|x| *x != t);
                            } else {
                                h.push(t);
                            }
                            self.layout_changed = Some(self.layout.clone());
                        }
                        out
                    }
                    i if i >= MORE_TOOL => {
                        if let Some((_, title)) = TOOLBAR.get(i - MORE_TOOL) {
                            let t = tool_title(title).to_string();
                            let h = &mut self.layout.hidden_tools;
                            if h.contains(&t) {
                                h.retain(|x| *x != t);
                            } else {
                                h.push(t);
                            }
                            self.layout_changed = Some(self.layout.clone());
                        }
                        out
                    }
                    _ => out,
                };
            }
            Request::RowMenu(tree, i, at) => {
                self.row_menu_wanted = Some((tree, i, at));
                return out;
            }
            Request::FramesMenu(at) => {
                self.frames_menu_wanted = Some(at);
                return out;
            }
            Request::RowAction(tree, i, id) => return self.row_action(tree, i, id),
            Request::ToggleAddressBreakpoint(a) => {
                match self.address_breakpoints.iter().position(|b| *b == a) {
                    Some(i) => {
                        self.address_breakpoints.remove(i);
                    }
                    None => self.address_breakpoints.push(a),
                }
                self.send_address_breakpoints();
                return out;
            }
            Request::SelectSession(i) if i < self.sessions.len() => {
                self.current = i;
                self.sessions[i].changed = true;
                out.push(self.shown_place());
                return out;
            }
            Request::CloseSession(i) if i < self.sessions.len() => {
                end_session(&mut self.sessions[i]);
                self.session_ended(i);
                self.sessions.remove(i);
                // The next tab takes its place, as the Run window's.
                if self.current > i {
                    self.current -= 1;
                }
                self.current = self.current.min(self.sessions.len().saturating_sub(1));
                if let Some(s) = self.sessions.get_mut(self.current) {
                    s.changed = true;
                }
                out.push(self.shown_place());
                return out;
            }
            _ => {}
        }
        let files = self.breakpoints.files();
        let to_console = matches!(req, Request::EvaluateInConsole(_));
        let over_instruction = matches!(req, Request::StepOverInstruction);
        let show_memory = matches!(req, Request::ShowInMemory(_));
        // An Inspect window's tree is its own session's.
        let si = match &req {
            Request::Toggle(tree, _) => self.session_for(*tree),
            _ => self.current,
        };
        let Some(s) = self.sessions.get_mut(si) else {
            return out;
        };
        let t = s.thread_id();
        match req {
            // Resume with threads frozen (S22): the others alone.
            Request::Resume if s.phase == Phase::Stopped && !s.frozen.is_empty() => {
                let run: Vec<i64> = s
                    .threads
                    .iter()
                    .map(|th| th.id)
                    .filter(|id| !s.frozen.contains(id))
                    .collect();
                if s.can_single_thread {
                    for id in &run {
                        s.send(
                            "continue",
                            json!({ "threadId": id, "singleThread": true }),
                            Pending::Other,
                        );
                    }
                } else if let Some(c) = s.adapter.continue_threads {
                    s.send(
                        "evaluate",
                        protocol::evaluate(c.list, None, protocol::EvalContext::Repl),
                        Pending::ThreadList(run),
                    );
                } else {
                    out.push(Effect::Notice(
                        "This debugger can't keep threads frozen: all of them resumed".into(),
                    ));
                    s.send("continue", protocol::thread_args(t), Pending::Other);
                }
                s.phase = Phase::Running;
                s.resumed();
                out.push(Effect::Resumed);
            }
            // Parallel Stacks (S22): that thread, its stack as it was
            // read, that frame.
            Request::StackFrameOf(t, i) => {
                if let Some(frames) = s.all_stacks.get(&t).cloned()
                    && i < frames.len()
                {
                    s.thread = Some(t);
                    s.frames = frames;
                    s.frame = i;
                    s.refresh_frame(&self.watches);
                    s.changed = true;
                    if let Some((p, l)) = s.place() {
                        out.push(Effect::Show(p, l));
                    }
                }
            }
            // Freeze or Unfreeze the shown thread (S22).
            Request::FreezeThread => {
                if let Some(id) = s.thread
                    && !s.frozen.remove(&id)
                {
                    s.frozen.insert(id);
                }
                s.changed = true;
            }
            Request::Resume | Request::StepOver | Request::StepInto | Request::StepOut
                if s.phase == Phase::Stopped =>
            {
                let cmd = match req {
                    Request::Resume => "continue",
                    Request::StepOver => "next",
                    Request::StepInto => "stepIn",
                    _ => "stepOut",
                };
                s.send(cmd, protocol::thread_args(t), Pending::Other);
                s.phase = Phase::Running;
                s.resumed();
                out.push(Effect::Resumed);
            }
            Request::ForceStepInto if s.phase == Phase::Stopped => {
                let cmds = s.adapter.force_step_into.clone().unwrap_or_default();
                let repl = |s: &mut Session, c: &str| {
                    s.send(
                        "evaluate",
                        protocol::evaluate(c, None, protocol::EvalContext::Repl),
                        Pending::Other,
                    );
                };
                for c in &cmds.before {
                    repl(s, c);
                }
                s.send("stepIn", protocol::thread_args(t), Pending::Other);
                for c in &cmds.after {
                    repl(s, c);
                }
                s.phase = Phase::Running;
                s.resumed();
                out.push(Effect::Resumed);
            }
            Request::CopyStack if !s.frames.is_empty() => {
                let thread = s
                    .threads
                    .iter()
                    .find(|th| Some(th.id) == s.thread)
                    .map(|th| format!("\"{}\"\n", th.name))
                    .unwrap_or_default();
                let frames: String = s
                    .frames
                    .iter()
                    .map(|f| format!("{}\n", frame_text(f)))
                    .collect();
                out.push(Effect::CopyText(format!("{thread}{frames}")));
            }
            Request::Pause if s.phase == Phase::Running => {
                s.send("pause", protocol::thread_args(t), Pending::Other);
            }
            // Set Execution Point (S22): the line's jump targets first.
            Request::SetExecutionPoint(path, line) if s.phase == Phase::Stopped => {
                if let (false, Some(jump)) = (s.can_goto, s.adapter.jump) {
                    // Its console's jump (a command a line), then the
                    // stack read again (no stop is reported for it).
                    let text = jump(&path, line);
                    let lines: Vec<&str> = text.lines().collect();
                    for (i, c) in lines.iter().enumerate() {
                        let last = i + 1 == lines.len();
                        s.send(
                            "evaluate",
                            protocol::evaluate(c, None, protocol::EvalContext::Repl),
                            if last {
                                Pending::Jumped
                            } else {
                                Pending::Other
                            },
                        );
                    }
                } else if !s.can_goto {
                    out.push(Effect::Notice(
                        "This debugger can't set the execution point".into(),
                    ));
                } else {
                    s.send(
                        "gotoTargets",
                        json!({
                            "source": { "path": path.display().to_string() },
                            "line": line + 1,
                        }),
                        Pending::GotoTargets,
                    );
                }
            }
            Request::Stop => {
                self.stop();
                out.push(Effect::Resumed);
                out.push(Effect::Ended);
            }
            // IntelliJ's `ShowExecutionPointAction`: back to the thread
            // that stopped, its top frame, and there in the editor.
            Request::ShowExecutionPoint if s.phase == Phase::Stopped => {
                if s.stopped_thread.is_some() && s.thread != s.stopped_thread {
                    s.thread = s.stopped_thread;
                    s.resumed();
                    s.send(
                        "stackTrace",
                        protocol::stack_trace(s.thread_id()),
                        Pending::StackTrace,
                    );
                } else {
                    let top = s.frames.iter().position(|f| f.path.is_some()).unwrap_or(0);
                    if s.frame != top {
                        s.frame = top;
                        s.refresh_frame(&self.watches);
                    }
                    if let Some((p, l)) = s.place() {
                        out.push(Effect::Show(p, l));
                    }
                }
            }
            Request::Frame(i) if i < s.frames.len() => {
                s.frame = i;
                s.refresh_frame(&self.watches);
                // A frame without source shows its instructions (as
                // CLion's), and an open Disassembly view follows.
                if s.can_disassemble
                    && (s.follow_disassembly || s.frames[i].path.is_none())
                    && s.disassemble()
                    && !s.follow_disassembly
                {
                    s.follow_disassembly = true;
                    self.disasm_for = Some(s.id);
                    out.push(Effect::ShowDisassembly);
                }
                if let Some((p, l)) = s.place() {
                    out.push(Effect::Show(p, l));
                }
            }
            Request::Thread(i) if s.phase == Phase::Stopped && i < s.threads.len() => {
                let id = s.threads[i].id;
                if s.thread != Some(id) {
                    s.thread = Some(id);
                    s.resumed();
                    s.send("stackTrace", protocol::stack_trace(id), Pending::StackTrace);
                }
            }
            Request::Toggle(tree, i) => {
                let refresh = s.refresh;
                let rows = s.rows(tree);
                let Some(row) = rows.get(i).cloned() else {
                    return out;
                };
                if row.expanded {
                    // Collapse: drop its descendants.
                    let end = (i + 1..rows.len())
                        .find(|&j| rows[j].depth <= row.depth)
                        .unwrap_or(rows.len());
                    rows.drain(i + 1..end);
                    rows[i].expanded = false;
                    s.changed = true;
                } else if row.var.variables_reference != 0 {
                    rows[i].expanded = true;
                    let r = row.var.variables_reference;
                    s.send(
                        "variables",
                        json!({ "variablesReference": r }),
                        Pending::Variables(tree, Some(r), refresh),
                    );
                }
            }
            Request::AddWatch(w) => {
                let w = w.trim().to_string();
                if !w.is_empty() && !self.watches.contains(&w) {
                    self.watches.push(w);
                    if s.phase == Phase::Stopped {
                        s.refresh_frame(&self.watches);
                    }
                }
            }
            Request::RemoveWatch(i) if i < self.watches.len() => {
                self.watches.remove(i);
                if s.phase == Phase::Stopped {
                    s.refresh_frame(&self.watches);
                }
            }
            Request::Evaluate(e) if s.phase == Phase::Stopped && !e.trim().is_empty() => {
                let frame = s.frame_id();
                s.eval = vec![VarRow::top(Variable {
                    name: e.trim().to_string(),
                    value: "…".into(),
                    ty: None,
                    variables_reference: 0,
                    ..Default::default()
                })];
                s.changed = true;
                s.send(
                    "evaluate",
                    // The watch context: the value as the tree shows it (the REPL's
                    // is lldb's console text, `(type) $0 = …`).
                    protocol::evaluate(e.trim(), frame, protocol::EvalContext::Watch),
                    Pending::Evaluate,
                );
            }
            // The debugger console (S14): the line echoed after its
            // prompt, evaluated in the selected frame (if stopped).
            Request::ReplInput(text) | Request::EvaluateInConsole(text) => {
                let Some(c) = s.adapter.console else {
                    return out;
                };
                let text = text.trim().to_string();
                if text.is_empty() {
                    return out;
                }
                if to_console {
                    *self.tab.borrow_mut() = 2;
                }
                if self.history.last() != Some(&text) {
                    self.history.push(text.clone());
                }
                self.history_at = None;
                // On a line of its own, after output that didn't end one.
                if !s.repl.is_empty() && !s.repl.ends_with('\n') {
                    s.repl_add(crate::console::Kind::Out, "\n");
                }
                s.repl_add(
                    crate::console::Kind::Input,
                    &format!("{}{text}\n", c.prompt),
                );
                let frame = if s.phase == Phase::Stopped {
                    s.frame_id()
                } else {
                    None
                };
                s.send(
                    "evaluate",
                    protocol::evaluate(&text, frame, protocol::EvalContext::Repl),
                    Pending::Repl,
                );
            }
            // Typing closes what Tab offered.
            Request::ReplTyped(_) => self.completions_armed.set(false),
            Request::ReplComplete(text)
                if s.can_complete
                    && s.adapter.console.is_some()
                    && matches!(s.phase, Phase::Running | Phase::Stopped) =>
            {
                if text.trim().is_empty() {
                    s.completions = Some((text, Vec::new()));
                } else {
                    let mut args = json!({ "text": text, "column": text.chars().count() + 1 });
                    if s.phase == Phase::Stopped
                        && let Some(f) = s.frame_id()
                    {
                        args["frameId"] = json!(f);
                    }
                    s.send("completions", args, Pending::Completions(text));
                }
            }
            // The Disassembly view (S14).
            Request::ShowDisassembly if s.phase == Phase::Stopped => {
                if !s.can_disassemble {
                    out.push(Effect::Notice("This debugger can't disassemble".into()));
                } else if s.disassemble() {
                    s.follow_disassembly = true;
                    self.disasm_for = Some(s.id);
                    out.push(Effect::ShowDisassembly);
                }
            }
            Request::StepOverInstruction | Request::StepIntoInstruction
                if s.phase == Phase::Stopped =>
            {
                let cmd = if over_instruction { "next" } else { "stepIn" };
                let mut args = protocol::thread_args(t);
                if s.can_step_instructions {
                    args["granularity"] = json!("instruction");
                }
                s.send(cmd, args, Pending::Other);
                s.phase = Phase::Running;
                s.resumed();
                out.push(Effect::Resumed);
            }
            // The Memory View (S14).
            Request::MemoryGo(text) | Request::ShowInMemory(text) if s.can_read_memory => {
                let text = text.trim().to_string();
                if show_memory {
                    *self.tab.borrow_mut() = 2 + s.adapter.console.is_some() as usize;
                }
                if text.is_empty() {
                    return out;
                }
                match protocol::address(&text) {
                    Some(a) => s.memory_at(format!("0x{a:x}")),
                    None => {
                        let frame = if s.phase == Phase::Stopped {
                            s.frame_id()
                        } else {
                            None
                        };
                        s.memory = Some(Memory {
                            message: "…".into(),
                            ..s.memory.clone().unwrap_or_default()
                        });
                        s.send(
                            "evaluate",
                            protocol::evaluate(&text, frame, protocol::EvalContext::Watch),
                            Pending::MemoryAddress(text),
                        );
                    }
                }
            }
            Request::MemoryPage(by) if s.memory.is_some() => {
                if let Some(m) = &mut s.memory {
                    m.offset += by * MEMORY_PAGE;
                }
                s.read_memory();
            }
            Request::RunToCursor => out.push(Effect::RunToCursor),
            Request::OpenAt(p, l) => out.push(Effect::Open(p, l)),
            Request::ShowEvaluate => out.push(Effect::ShowEvaluate),
            Request::SetValue(i, at) => {
                if s.phase == Phase::Stopped && s.can_set_values {
                    out.push(Effect::EditValue(i, at));
                } else if s.phase == Phase::Stopped {
                    out.push(Effect::Notice("This debugger can't set values".into()));
                }
            }
            Request::ShowBreakpoints => out.push(Effect::ShowBreakpoints),
            _ => {}
        }
        let _ = files;
        out
    }

    /// A Variables row's menu row chosen (S14), IntelliJ's
    /// `XDebugger.ValueGroup` and its watches' actions.
    fn row_action(&mut self, tree: VarTree, i: usize, id: usize) -> Vec<Effect> {
        let mut out = Vec::new();
        // The watches' own, on the frame tree's first rows.
        match id {
            ROW_NEW_WATCH => {
                self.focus_watch = true;
                return out;
            }
            ROW_REMOVE_WATCH => return self.act(Request::RemoveWatch(i)),
            ROW_REMOVE_ALL_WATCHES => {
                self.watches.clear();
                if let Some(s) = self.sessions.get_mut(self.current)
                    && s.phase == Phase::Stopped
                {
                    s.refresh_frame(&self.watches);
                }
                return out;
            }
            ROW_EDIT_WATCH => {
                self.edit_wanted = Some((EditKind::Watch, i));
                return out;
            }
            // Duplicate Watch (S19): the same expression again, below it.
            ROW_DUPLICATE_WATCH => {
                if let Some(w) = self.watches.get(i).cloned() {
                    self.watches.insert(i + 1, w);
                    if let Some(s) = self.sessions.get_mut(self.current)
                        && s.phase == Phase::Stopped
                    {
                        s.refresh_frame(&self.watches);
                    }
                }
                return out;
            }
            ROW_VIEW_HEX => {
                out.push(Effect::ToggleHex);
                return out;
            }
            ROW_SET_VALUE => {
                self.edit_wanted = Some((EditKind::Value, i));
                return out;
            }
            _ => {}
        }
        let si = self.session_for(tree);
        let Some(s) = self.sessions.get_mut(si) else {
            return out;
        };
        let watches = s.watch_count;
        let Some(row) = s.rows(tree).get(i).cloned() else {
            return out;
        };
        let v = row.var;
        // What evaluates to it: the adapter's expression, else its name
        // (a watch's is its expression).
        let expr = v.evaluate_name.clone().unwrap_or_else(|| v.name.clone());
        match id {
            ROW_INSPECT => {
                self.next_inspect += 1;
                let n = self.next_inspect;
                s.inspect.insert(n, vec![VarRow::top(v)]);
                self.inspect_wanted = Some(n);
            }
            ROW_COPY_VALUE => out.push(Effect::CopyText(v.value)),
            ROW_COMPARE => out.push(Effect::CompareWithClipboard(v.value)),
            ROW_COPY_NAME => out.push(Effect::CopyText(v.name)),
            ROW_EVALUATE => out.push(Effect::Evaluate(expr)),
            ROW_EVALUATE_IN_CONSOLE => return self.act(Request::EvaluateInConsole(expr)),
            // Its memory: the adapter's reference, else the address in
            // its value, else its expression's (CLion's Show in Memory
            // View).
            ROW_SHOW_IN_MEMORY => {
                let at = v
                    .memory_reference
                    .clone()
                    .or_else(|| protocol::address_in(&v.value).map(|a| format!("0x{a:x}")))
                    .unwrap_or(expr);
                return self.act(Request::ShowInMemory(at));
            }
            ROW_ADD_WATCH => return self.act(Request::AddWatch(expr)),
            ROW_JUMP_SOURCE if v.declaration_location != 0 => {
                s.send(
                    "locations",
                    json!({ "locationReference": v.declaration_location }),
                    Pending::Locations(v.name),
                );
            }
            // A local's declaration: its first mention in the function.
            ROW_JUMP_SOURCE
                if tree == VarTree::Frame
                    && row.depth == 0
                    && i >= watches
                    && !(v.value.is_empty() && v.ty.is_none()) =>
            {
                out.push(Effect::GoToLocal(v.name))
            }
            ROW_JUMP_SOURCE => {
                out.push(Effect::Notice(format!("No source for '{}'", v.name)));
            }
            ROW_JUMP_TYPE => match v.ty {
                Some(t) if !t.trim().is_empty() => out.push(Effect::GoToType(t)),
                _ => out.push(Effect::Notice(format!("No type for '{}'", v.name))),
            },
            _ => {}
        }
        out
    }

    /// The session a tree's rows are in: an Inspect window's own, else the
    /// one shown.
    fn session_for(&self, tree: VarTree) -> usize {
        match tree {
            VarTree::Inspect(n) => self
                .sessions
                .iter()
                .position(|s| s.inspect.contains_key(&n))
                .unwrap_or(self.current),
            _ => self.current,
        }
    }

    /// The menu's rows for row `i` of `tree` (IntelliJ's order): a watch's
    /// own actions first, then the value's.
    fn row_menu_entries(&self, tree: VarTree, i: usize) -> Vec<oxide_ui::kit::widgets::MenuEntry> {
        use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
        let s = self.sessions.get(self.session_for(tree));
        let stopped = s.is_some_and(|s| s.phase == Phase::Stopped);
        let rows: &[VarRow] = match (s, tree) {
            (Some(s), VarTree::Frame) => &s.vars,
            (Some(s), VarTree::Eval) => &s.eval,
            (Some(s), VarTree::Hover) => &s.hover,
            (Some(s), VarTree::Inspect(n)) => s.inspect.get(&n).map_or(&[], Vec::as_slice),
            (None, _) => &[],
        };
        let row = rows.get(i);
        let watch = tree == VarTree::Frame && s.is_some_and(|s| i < s.watch_count);
        let scope =
            row.is_some_and(|r| r.depth == 0 && r.var.value.is_empty() && r.var.ty.is_none());
        let value = row.is_some() && !scope;
        let item = |title: &str, keys: &str, id: usize, on: bool| {
            let mut m = MenuRow::new(title, id);
            m.keys = keys.into();
            m.enabled = on;
            MenuEntry::Item(m)
        };
        let mut out = Vec::new();
        if tree == VarTree::Frame {
            out.push(item("New Watch…", "", ROW_NEW_WATCH, true));
            if watch {
                out.push(item("Remove Watch", "⌫", ROW_REMOVE_WATCH, true));
                out.push(item("Remove All Watches", "", ROW_REMOVE_ALL_WATCHES, true));
                out.push(item("Edit Watch", "", ROW_EDIT_WATCH, true));
                out.push(item("Duplicate Watch", "", ROW_DUPLICATE_WATCH, true));
            }
            out.push(MenuEntry::Separator);
        }
        let can_set = tree == VarTree::Frame
            && !watch
            && value
            && s.is_some_and(|s| s.can_set_values)
            && stopped;
        let console = self.console_ready();
        out.extend([
            item("Inspect…", "", ROW_INSPECT, value && stopped),
            item("Set Value…", "F2", ROW_SET_VALUE, can_set),
            item("Copy Value", "⌘C", ROW_COPY_VALUE, value),
            item("Compare Value with Clipboard", "", ROW_COMPARE, value),
            item("Copy Name", "", ROW_COPY_NAME, row.is_some()),
            MenuEntry::Separator,
            item(
                "Evaluate Expression…",
                "⌥F8",
                ROW_EVALUATE,
                value && stopped,
            ),
            item(
                "Evaluate in Console",
                "",
                ROW_EVALUATE_IN_CONSOLE,
                value && stopped && console,
            ),
            item("Add to Watches", "", ROW_ADD_WATCH, value && !watch),
            item(
                "Show in Memory View",
                "",
                ROW_SHOW_IN_MEMORY,
                value && stopped && s.is_some_and(|s| s.can_read_memory),
            ),
            MenuEntry::Separator,
            item("Jump to Source", "F4", ROW_JUMP_SOURCE, value && stopped),
            item(
                "Jump to Type Source",
                "⇧F4",
                ROW_JUMP_TYPE,
                value && stopped && row.is_some_and(|r| r.var.ty.is_some()),
            ),
            MenuEntry::Separator,
        ]);
        // View as Hex (S19): a check, the setting's.
        let mut hex = MenuRow::new("View as Hex", ROW_VIEW_HEX);
        if self.prefs.hex {
            hex = hex.icon(oxide_ui::icons::actions_checked());
        }
        hex.enabled = s.is_some_and(|s| s.can_format);
        out.push(MenuEntry::Item(hex));
        out
    }

    /// Where the shown session is stopped (to show it), else that no line
    /// is current.
    fn shown_place(&self) -> Effect {
        match self
            .session()
            .filter(|s| s.phase == Phase::Stopped)
            .and_then(|s| s.place())
        {
            Some((p, l)) => Effect::Show(p, l),
            None => Effect::Resumed,
        }
    }

    /// Ask for a hovered expression's value (the editor's hover while
    /// stopped); it shows when it comes.
    pub fn hover(&mut self, expr: &str) {
        if let Some(s) = self.sessions.get_mut(self.current)
            && s.phase == Phase::Stopped
        {
            let frame = s.frame_id();
            s.hover.clear();
            s.send(
                "evaluate",
                protocol::evaluate(expr, frame, protocol::EvalContext::Hover),
                Pending::Hover(expr.to_string()),
            );
        }
    }

    /// Set Value (D-476): edit the frame tree's row `i`'s value in place,
    /// at `at`.
    pub fn edit_value(&mut self, tree: &mut WidgetTree, i: usize, at: Rect) {
        self.edit_row(tree, EditKind::Value, i, at);
    }

    /// Set Value's or Edit Watch's editor over row `i`, at `at`.
    fn edit_row(&mut self, tree: &mut WidgetTree, kind: EditKind, i: usize, at: Rect) {
        self.cancel_edit(tree);
        let Some(s) = self.sessions.get_mut(self.current) else {
            return;
        };
        let Some(row) = s.rows(VarTree::Frame).get(i).cloned() else {
            return;
        };
        let text = match kind {
            EditKind::Value => row.var.value,
            EditKind::Watch => row.var.name,
        };
        let outcome: EditOutcome = Rc::default();
        let o = outcome.clone();
        let edit =
            oxide_ui::kit::widgets::InlineEdit::new(&text, theme::ui_font(), 12.0, ROW - 2.0)
                .min_width(120.0)
                .on_done(move |_, v| *o.borrow_mut() = Some(v.map(str::to_string)));
        let overlay = tree.show_overlay(
            edit,
            at,
            OverlayOptions {
                placement: Placement::At,
                gap: 0.0,
                takes_keys_first: true,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        tree.set_focus(Some(overlay));
        self.editing = Some((overlay, kind, i, outcome));
    }

    fn cancel_edit(&mut self, tree: &mut WidgetTree) {
        if let Some((overlay, ..)) = self.editing.take() {
            tree.close_overlay(overlay);
        }
    }

    /// Each frame: Set Value's editor, once it ended: the value sent
    /// (`setVariable`, to the row's parent: the row above it one level
    /// out, else the locals scope).
    pub fn poll_edit(&mut self, tree: &mut WidgetTree) {
        let Some((overlay, kind, i, outcome)) = &self.editing else {
            return;
        };
        let ended = outcome.borrow_mut().take();
        if ended.is_none() && tree.is_overlay(*overlay) {
            return;
        }
        let (overlay, kind, i) = (*overlay, *kind, *i);
        self.editing = None;
        tree.close_overlay(overlay);
        if let Some(v) = self.ids.borrow().as_ref().map(|ids| ids.vars) {
            tree.set_focus(Some(v));
        }
        let Some(value) = ended.flatten() else { return };
        // Edit Watch: its expression replaced (an empty one removes it).
        if kind == EditKind::Watch {
            let value = value.trim().to_string();
            if i < self.watches.len() {
                if value.is_empty() {
                    self.watches.remove(i);
                } else if !self.watches.contains(&value) {
                    self.watches[i] = value;
                }
                if let Some(s) = self.sessions.get_mut(self.current)
                    && s.phase == Phase::Stopped
                {
                    s.refresh_frame(&self.watches);
                }
            }
            return;
        }
        let Some(s) = self.sessions.get_mut(self.current) else {
            return;
        };
        if s.phase != Phase::Stopped {
            return;
        }
        let locals = s.locals_ref;
        let refresh = s.refresh;
        let rows = s.rows(VarTree::Frame);
        let Some(row) = rows.get(i).cloned() else {
            return;
        };
        let parent = parent_ref(rows, i, locals);
        if parent == 0 {
            return;
        }
        s.send(
            "setVariable",
            json!({ "variablesReference": parent, "name": row.var.name, "value": value }),
            Pending::SetVariable(i, refresh),
        );
    }

    /// Reload Changed Classes can run: a session with a reload build,
    /// running or stopped, not already reloading (D-480).
    pub fn can_reload(&self) -> bool {
        self.session().is_some_and(|s| {
            s.reload.is_some()
                && s.reloading.is_none()
                && matches!(s.phase, Phase::Running | Phase::Stopped)
        })
    }

    /// Reload Changed Classes (D-480): the plan's build, on a worker (its
    /// output in the Console); then the adapter asked to load what changed.
    pub fn reload_classes(&mut self, waker: &Waker) {
        if !self.can_reload() {
            return;
        }
        let Some(s) = self.sessions.get_mut(self.current) else {
            return;
        };
        let Some(b) = s.reload.clone() else { return };
        s.say(&format!(
            "Reloading changed classes: {} {}",
            b.program,
            b.args.join(" ")
        ));
        let (tx, rx) = channel();
        let w = waker.clone();
        let _ = std::thread::Builder::new()
            .name("debug-reload".into())
            .spawn(move || {
                let out = std::process::Command::new(&b.program)
                    .args(&b.args)
                    .envs(b.env.iter().cloned())
                    .current_dir(&b.cwd)
                    .stdin(std::process::Stdio::null())
                    .output();
                let r = match out {
                    Ok(o) if o.status.success() => Ok(()),
                    Ok(o) => {
                        let mut text = String::from_utf8_lossy(&o.stdout).into_owned();
                        text.push_str(&String::from_utf8_lossy(&o.stderr));
                        Err(format!("The build failed:\n{}", text.trim_end()))
                    }
                    Err(e) => Err(format!("Can't run {}: {e}", b.program)),
                };
                let _ = tx.send(r);
                w.wake();
            });
        s.reloading = Some(rx);
    }

    /// Send the exception breakpoints again (one was turned on or off),
    /// to every session that isn't muted.
    pub fn exceptions_changed(&mut self) {
        for s in &mut self.sessions {
            if s.adapter.offers_exceptions
                && matches!(s.phase, Phase::Running | Phase::Stopped)
                && !self.muted.contains(&s.name)
            {
                let filters = self.breakpoints.exception_filters(s.adapter.adapter_id);
                s.send(
                    "setExceptionBreakpoints",
                    json!({ "filters": filters }),
                    Pending::Other,
                );
                let functions = self.breakpoints.function_breakpoints(s.adapter.adapter_id);
                s.send(
                    "setFunctionBreakpoints",
                    Breakpoints::function_breakpoints_args(&functions),
                    Pending::Other,
                );
            }
        }
    }

    /// Send `path`'s breakpoints again (one was added, removed or moved),
    /// to every session that isn't muted.
    pub fn breakpoints_changed(&mut self, path: &Path) {
        let sets = self.breakpoints.sets_for(path);
        for s in &mut self.sessions {
            if matches!(s.phase, Phase::Running | Phase::Stopped) && !self.muted.contains(&s.name) {
                for (p, ids, bps) in &sets {
                    s.send(
                        "setBreakpoints",
                        protocol::set_breakpoints(p, bps),
                        Pending::SetBreakpoints(ids.clone()),
                    );
                }
            }
        }
    }

    // ── Each frame ──────────────────────────────────────────────────────

    /// Take the build's and the adapter's news; return what the workbench
    /// should do.
    pub fn poll(&mut self, waker: Option<&Waker>) -> Vec<Effect> {
        let mut out = Vec::new();
        let rules = if self.sessions.is_empty() {
            Vec::new()
        } else {
            self.breakpoints.stop_rules()
        };
        for i in 0..self.sessions.len() {
            let muted = self.muted.contains(&self.sessions[i].name);
            let (sources, exceptions) = self.breakpoint_sets(&self.sessions[i], muted);
            let addresses = self.address_breakpoints_for(&self.sessions[i]);
            let mut verified = Vec::new();
            let effects = poll_session(
                &mut self.sessions[i],
                &self.watches,
                (&sources, &exceptions, &addresses),
                waker,
                &mut verified,
                &rules,
            );
            for (id, v) in verified {
                if let Some(b) = self.breakpoints.list.iter_mut().find(|b| b.id == id) {
                    b.verified = Some(v);
                }
            }
            // Removed once hit (S19).
            for e in &effects {
                if let Effect::RemoveBreakpoint(id) = e
                    && let Some(at) = self.breakpoints.list.iter().position(|b| b.id == *id)
                {
                    let b = self.breakpoints.list.remove(at);
                    let mut files = vec![b.path.clone()];
                    for d in &mut self.breakpoints.list {
                        if d.after == Some(b.id) {
                            d.after = None;
                            files.push(d.path.clone());
                        }
                    }
                    files.dedup();
                    for f in files {
                        self.breakpoints_changed(&f);
                    }
                }
            }
            if effects.contains(&Effect::Ended) {
                self.session_ended(i);
            }
            // The shown session's news; another's that stopped becomes
            // the one shown (IntelliJ selects the session that paused);
            // others' notices only.
            if i != self.current && effects.contains(&Effect::Stopped) {
                self.current = i;
                self.sessions[i].changed = true;
            }
            if i == self.current {
                out.extend(effects);
            } else {
                out.extend(
                    effects
                        .into_iter()
                        .filter(|e| matches!(e, Effect::Notice(_))),
                );
            }
        }
        out
    }

    /// Bring the Debug window's widgets up to date.
    /// The empty state while nothing's been debugged (D-239); a finished
    /// session stays shown as before.
    pub fn sync_empty(&self, tree: &mut WidgetTree) {
        if let Some(e) = *self.empty.borrow() {
            let none = self.sessions.is_empty();
            if tree.is_hidden(e) == none {
                tree.set_hidden(e, !none);
            }
            // Its header's Debugger and Console tabs too.
            if let Some(bar) = *self.title_tabs.borrow()
                && tree.is_hidden(bar) != none
            {
                tree.set_hidden(bar, none);
            }
        }
    }

    /// The empty state's links clicked since the last call.
    pub fn take_empty_links(&self) -> Vec<EmptyLink> {
        std::mem::take(&mut *self.empty_links.borrow_mut())
    }

    /// The empty state, once built.
    #[cfg(test)]
    pub fn empty_state(&self) -> Option<WidgetId> {
        *self.empty.borrow()
    }

    pub fn sync_ui(&mut self, tree: &mut WidgetTree) {
        // Evaluate's other mode (S22): opened again, its text kept.
        if std::mem::take(&mut self.eval_mode_wanted)
            && let Some(e) = &self.eval
        {
            let (anchor, fragment, field) = (e.anchor, e.fragment, e.field);
            let text = tree
                .get_mut_quiet::<TextField>(field)
                .map(|f| f.text().to_string())
                .or_else(|| {
                    tree.get_mut_quiet::<EditorView>(field)
                        .map(|v| v.buffer.text())
                })
                .unwrap_or_default();
            self.show_evaluate_in(tree, anchor, &text, !fragment);
        }
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        // The views: Threads & Variables, Console, and the debugger's
        // console where the shown session's adapter has one (S14).
        let debugger_console = self.session().and_then(|s| s.adapter.console);
        let memory_view = self.session().is_some_and(|s| s.can_read_memory);
        let mut all: Vec<(String, Option<WidgetId>)> =
            vec![(VIEWS[0].to_string(), Some(ids.debugger))];
        // Separate Watches (S22): a tab of their own after it.
        if self.layout.separate_watches {
            all.push(("Watches".into(), Some(ids.watches_box)));
        }
        all.push((VIEWS[1].to_string(), tree.parent(ids.console)));
        if let Some(c) = debugger_console {
            all.push((c.title.to_string(), tree.parent(ids.repl)));
        }
        // CLion's Memory View, for a debugger that reads memory (S14).
        if memory_view {
            all.push(("Memory View".into(), Some(ids.memory_box)));
        }
        // CLion's Parallel Stacks (S22).
        all.push(("Parallel Stacks".into(), Some(ids.stacks_box)));
        // Those the layout leaves out (S22), one always kept.
        self.all_views = all.iter().map(|(t, _)| t.clone()).collect();
        let kept: Vec<(String, Option<WidgetId>)> = all
            .iter()
            .filter(|(t, _)| !self.layout.hidden_views.contains(t))
            .cloned()
            .collect();
        let mut kept = if kept.is_empty() {
            all[..1].to_vec()
        } else {
            kept
        };
        // In the order they were dragged to (others after, as they come).
        let rank = |t: &String| {
            self.layout
                .view_order
                .iter()
                .position(|o| o == t)
                .unwrap_or(usize::MAX)
        };
        kept.sort_by_key(|(t, _)| rank(t));
        let views: Vec<String> = kept.iter().map(|(t, _)| t.clone()).collect();
        let boxes: Vec<Option<WidgetId>> = kept.iter().map(|(_, b)| *b).collect();
        let mut tab = *self.tab.borrow();
        if tab >= views.len() {
            tab = 0;
            *self.tab.borrow_mut() = 0;
        }
        if views != self.shown_views
            && let Some(b) = tree.get_mut_quiet::<TabBar>(ids.bar)
        {
            self.shown_views = views.clone();
            b.set_tabs(
                views
                    .iter()
                    .map(|v| TabItem {
                        title: v.clone(),
                        ..Default::default()
                    })
                    .collect(),
                Some(tab),
            );
            tree.get_mut::<TabBar>(ids.bar);
            tree.set_needs_layout();
        }
        let shown = boxes.get(tab).copied().flatten();
        for b in [
            Some(ids.debugger),
            Some(ids.watches_box),
            Some(ids.stacks_box),
            tree.parent(ids.console),
            tree.parent(ids.repl),
            Some(ids.memory_box),
        ]
        .into_iter()
        .flatten()
        {
            let hide = Some(b) != shown;
            if tree.is_hidden(b) != hide {
                tree.set_hidden(b, hide);
                tree.set_needs_layout();
                if !hide && Some(b) == tree.parent(ids.console) {
                    self.console_end = true;
                }
                if !hide && Some(b) == tree.parent(ids.repl) {
                    self.repl_end = true;
                    tree.set_focus(Some(ids.repl_field));
                }
                if !hide && b == ids.memory_box {
                    tree.set_focus(Some(ids.memory_field));
                }
            }
        }
        // The layout (S22): the frames' side, the watch field (in the
        // Watches tab when separate), the toolbar's buttons.
        for (w, hide) in [
            (ids.frames_box, self.layout.hide_frames),
            (ids.watch_row, self.layout.separate_watches),
        ] {
            if tree.is_hidden(w) != hide {
                tree.set_hidden(w, hide);
                tree.set_needs_layout();
            }
        }
        if self.layout.hidden_tools != self.shown_hidden_tools
            && let Some(b) = tree.get_mut::<IconBar>(ids.toolbar)
        {
            self.shown_hidden_tools = self.layout.hidden_tools.clone();
            for (i, (_, title)) in TOOLBAR.iter().enumerate() {
                let hide = i != MORE_BUTTON
                    && self
                        .layout
                        .hidden_tools
                        .iter()
                        .any(|t| tool_title(title) == t);
                b.set_hidden(i, hide);
            }
            tree.set_needs_layout();
        }
        // Follow the output, after the layout that sized the view.
        let repl_shown = shown.is_some() && shown == tree.parent(ids.repl);
        for (view, end, shown) in [
            (
                ids.console,
                &mut self.console_end,
                shown.is_some() && shown == tree.parent(ids.console),
            ),
            (ids.repl, &mut self.repl_end, repl_shown),
        ] {
            let h = tree.frame(view).h;
            if *end && shown && h > 0.0 {
                *end = false;
                if let Some(e) = tree.get_mut::<EditorView>(view) {
                    // The last line at the bottom (not scrolled past the end).
                    let all = e.buffer.line_count() as f32 * e.line_height();
                    e.set_scroll_y(all - h);
                }
            }
        }
        if let Some(b) = tree.get_mut_quiet::<TabBar>(ids.bar)
            && b.selected() != Some(tab)
        {
            let rects = b.set_selected(Some(tab));
            for r in rects {
                tree.invalidate(r);
            }
        }
        // The fields' Enter and Escape.
        let keys: Vec<BoxKey> = self.keys.borrow_mut().drain(..).collect();
        for k in keys {
            match k {
                BoxKey::WatchEnter | BoxKey::WatchEnter2 => {
                    let field = if k == BoxKey::WatchEnter {
                        ids.watch
                    } else {
                        ids.watch2
                    };
                    let text = tree
                        .get_mut_quiet::<TextField>(field)
                        .map(|f| f.text().to_string())
                        .unwrap_or_default();
                    if !text.trim().is_empty() {
                        self.requests.borrow_mut().push(Request::AddWatch(text));
                        if let Some(f) = tree.get_mut::<TextField>(field) {
                            f.set_text("");
                        }
                    }
                }
                BoxKey::EvalEnter => {
                    if let Some(e) = &self.eval {
                        let text = tree
                            .get_mut_quiet::<TextField>(e.field)
                            .map(|f| f.text().to_string())
                            .or_else(|| {
                                tree.get_mut_quiet::<EditorView>(e.field)
                                    .map(|v| v.buffer.text())
                            })
                            .unwrap_or_default();
                        self.requests.borrow_mut().push(Request::Evaluate(text));
                    }
                }
                // An Evaluate window's Enter (S22): its expression
                // evaluated again (handled where its window's tree is).
                BoxKey::InspectEnter(n) => self.inspect_enters.push(n),
                BoxKey::EvalEscape => self.close_evaluate(tree),
                // The console's line, and its history (newest last).
                BoxKey::ReplEnter => {
                    let text = tree
                        .get_mut_quiet::<TextField>(ids.repl_field)
                        .map(|f| f.text().to_string())
                        .unwrap_or_default();
                    if !text.trim().is_empty() {
                        self.requests.borrow_mut().push(Request::ReplInput(text));
                        if let Some(f) = tree.get_mut::<TextField>(ids.repl_field) {
                            f.set_text("");
                        }
                    }
                }
                BoxKey::ReplUp | BoxKey::ReplDown if !self.history.is_empty() => {
                    let last = self.history.len() - 1;
                    let at = match (k, self.history_at) {
                        (BoxKey::ReplUp, None) => Some(last),
                        (BoxKey::ReplUp, Some(i)) => Some(i.saturating_sub(1)),
                        (_, Some(i)) if i < last => Some(i + 1),
                        _ => None,
                    };
                    self.history_at = at;
                    let text = at.map_or_else(String::new, |i| self.history[i].clone());
                    if let Some(f) = tree.get_mut::<TextField>(ids.repl_field) {
                        let n = text.len();
                        f.set_text(text);
                        f.select(n..n);
                    }
                }
                BoxKey::ReplUp | BoxKey::ReplDown => {}
                BoxKey::MemoryEnter => {
                    let text = tree
                        .get_mut_quiet::<TextField>(ids.memory_field)
                        .map(|f| f.text().to_string())
                        .unwrap_or_default();
                    self.requests.borrow_mut().push(Request::MemoryGo(text));
                }
                BoxKey::ReplComplete => {
                    let text = tree
                        .get_mut_quiet::<TextField>(ids.repl_field)
                        .map(|f| f.text().to_string())
                        .unwrap_or_default();
                    self.requests.borrow_mut().push(Request::ReplComplete(text));
                }
            }
        }
        if let Some(e) = &self.eval
            && !tree.is_overlay(e.overlay)
        {
            self.eval = None;
        }
        if let Some(h) = &self.hover
            && !tree.is_overlay(h.overlay)
        {
            self.hover = None;
        }
        // The toolbar: what applies now, and Mute Breakpoints on or off.
        let phase = self.session().map(|s| s.phase);
        let stopped = phase == Some(Phase::Stopped);
        let alive = phase.is_some_and(|p| p != Phase::Ended);
        let enabled: Vec<bool> = TOOLBAR
            .iter()
            .map(|(r, _)| match r {
                Request::Pause => phase == Some(Phase::Running),
                Request::Stop => alive,
                Request::Rerun | Request::Mute => phase.is_some(),
                Request::ShowBreakpoints | Request::More => true,
                _ => stopped,
            })
            .collect();
        let muted = self.muted();
        if let Some(b) = tree.get_mut_quiet::<IconBar>(ids.toolbar) {
            let mut rects: Vec<Rect> = Vec::new();
            if enabled != self.shown_tools {
                rects.extend(
                    enabled
                        .iter()
                        .enumerate()
                        .filter_map(|(i, on)| b.set_enabled(i, *on)),
                );
            }
            rects.extend(b.set_on(MUTE_BUTTON, muted));
            for r in rects {
                tree.invalidate(r);
            }
        }
        self.shown_tools = enabled;
        // The More menu: opened below its button; a row chosen.
        if std::mem::take(&mut self.more_wanted) {
            self.show_more(tree, ids.toolbar);
        }
        if let Some((menu, chosen)) = self.more_menu.take() {
            match chosen.take() {
                Some(i) => {
                    tree.close_overlay(menu);
                    self.requests.borrow_mut().push(Request::MoreChosen(i));
                }
                None if tree.is_overlay(menu) => self.more_menu = Some((menu, chosen)),
                None => {}
            }
        }
        // The Frames' menu (S19): Copy Stack.
        if let Some(at) = self.frames_menu_wanted.take() {
            use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
            if let Some((m, _)) = self.frames_menu.take() {
                tree.close_overlay(m);
            }
            let mut row = MenuRow::new("Copy Stack", 0);
            row.keys = "⌘C".into();
            // Freeze or Unfreeze the thread (S22, IntelliJ's).
            let frozen = self
                .session()
                .and_then(|s| s.thread.map(|t| s.frozen.contains(&t)))
                .unwrap_or(false);
            let freeze = MenuRow::new(
                if frozen {
                    "Unfreeze Thread"
                } else {
                    "Freeze Thread"
                },
                1,
            );
            let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
            let overlay = ContextMenu::show(
                tree,
                vec![
                    MenuEntry::Item(row),
                    MenuEntry::Separator,
                    MenuEntry::Item(freeze),
                ],
                at,
                chosen.clone(),
            );
            self.frames_menu = Some((overlay, chosen));
        }
        if let Some((menu, chosen)) = self.frames_menu.take() {
            match chosen.take() {
                Some(i) => {
                    tree.close_overlay(menu);
                    self.requests.borrow_mut().push(if i == 1 {
                        Request::FreezeThread
                    } else {
                        Request::CopyStack
                    });
                }
                None if tree.is_overlay(menu) => self.frames_menu = Some((menu, chosen)),
                None => {}
            }
        }
        // A Variables row's menu (S14), in its tree's window.
        if let Some((vt, row, at)) = self.row_menu_wanted.take() {
            self.show_row_menu(tree, vt, row, at);
        }
        if let Some(m) = self.row_menu.take() {
            let t = match m.win {
                Some(w) => tree.window_tree(w),
                None => Some(&mut *tree),
            };
            if let Some(t) = t {
                match m.chosen.take() {
                    Some(id) => {
                        t.close_overlay(m.overlay);
                        self.requests
                            .borrow_mut()
                            .push(Request::RowAction(m.tree, m.row, id));
                    }
                    None if t.is_overlay(m.overlay) => self.row_menu = Some(m),
                    None => {}
                }
            }
        }
        // New Watch: the watch field.
        if std::mem::take(&mut self.focus_watch) {
            tree.set_focus(Some(ids.watch));
        }
        // Set Value or Edit Watch from the menu: over the row as drawn.
        if let Some((kind, i)) = self.edit_wanted.take() {
            let b = tree.frame(ids.vars);
            let x = match kind {
                EditKind::Value => tree
                    .get_mut_quiet::<Vars>(ids.vars)
                    .and_then(|v| v.value_x.get(&i).copied())
                    .unwrap_or(120.0),
                EditKind::Watch => 26.0,
            };
            let at = Rect::new(b.x + x - 2.0, b.y + i as f32 * ROW, 1.0, ROW);
            self.edit_row(tree, kind, i, at);
        }
        self.sync_inspects(tree);
        self.sync_disassembly(tree);
        // The sessions' tabs in the header.
        let titles: Vec<String> = self.sessions.iter().map(|s| s.name.clone()).collect();
        // None with no session: compared with a tab that can't be selected,
        // every frame laid the whole window out again.
        let selected = (!self.sessions.is_empty()).then_some(self.current);
        if let Some(bar) = *self.title_tabs.borrow()
            && let Some(b) = tree.get_mut_quiet::<TabBar>(bar)
            && (titles != self.shown_tabs || b.selected() != selected)
        {
            self.shown_tabs = titles.clone();
            b.set_tabs(
                self.sessions
                    .iter()
                    .map(|s| TabItem {
                        title: s.name.clone(),
                        icon: Some(oxide_ui::icons::run_debug().clone()),
                        ..Default::default()
                    })
                    .collect(),
                selected,
            );
            tree.get_mut::<TabBar>(bar);
            tree.set_needs_layout();
        }
        let Some(s) = self.sessions.get_mut(self.current) else {
            return;
        };
        // Separate Watches switched (S22): the trees split again.
        if self.split_shown != Some(self.layout.separate_watches) {
            self.split_shown = Some(self.layout.separate_watches);
            s.changed = true;
        }
        if Some(s.id) != self.shown_session {
            self.shown_session = Some(s.id);
            s.changed = true;
            self.console_shown = 0;
            self.repl_shown = 0;
            self.repl_logged = 0;
            self.repl_doc.borrow_mut().clear();
            for v in [ids.console, ids.repl] {
                if let Some(e) = tree.get_mut::<EditorView>(v) {
                    let len = e.buffer.len_chars();
                    e.apply_edits_keeping_caret(vec![(0..len, String::new())]);
                }
            }
            // The console's prompt, as the field's hint.
            if let (Some(c), Some(f)) =
                (s.adapter.console, tree.get_mut::<TextField>(ids.repl_field))
            {
                f.placeholder = format!("{}a command or an expression, then Enter", c.prompt);
            }
        }
        if !s.changed {
            return;
        }
        s.changed = false;
        if s.console.len() > self.console_shown {
            let more = s.console[self.console_shown..].replace("\r\n", "\n");
            self.console_shown = s.console.len();
            if let Some(e) = tree.get_mut::<EditorView>(ids.console) {
                let len = e.buffer.len_chars();
                e.apply_edits_keeping_caret(vec![(len..len, more)]);
                e.buffer.mark_saved();
            }
            self.console_end = true;
        }
        // The debugger console's (S14).
        // The console's pieces, styled, those the filter keeps (S25); all
        // again when the filter changes.
        if self.repl_level != self.prefs.console_level {
            self.repl_level = self.prefs.console_level;
            self.repl_logged = 0;
            self.repl_doc.borrow_mut().clear();
        }
        if s.repl_log.len() > self.repl_logged {
            use crate::console::Kind;
            let level = self.repl_level;
            let mut doc = self.repl_doc.borrow_mut();
            for (kind, text) in &s.repl_log[self.repl_logged..] {
                let severity = match kind {
                    Kind::Err => 2,
                    Kind::System => 1,
                    _ => 0,
                };
                // What was typed, and answers, always.
                if severity < level && *kind != Kind::Input {
                    continue;
                }
                doc.write_bytes(text.replace("\r\n", "\n").as_bytes(), *kind);
            }
            drop(doc);
            self.repl_logged = s.repl_log.len();
            self.repl_shown = s.repl.len();
            crate::run::show_changes(tree, ids.repl, &self.repl_doc);
            self.repl_end = true;
        }
        // A link in it clicked: its file opened.
        let clicks = tree
            .get_mut_quiet::<EditorView>(ids.repl)
            .map(|e| {
                e.take_clicks()
                    .into_iter()
                    .map(|at| {
                        let (line, col) = e.buffer.char_to_line_col(at);
                        (e.buffer.line(line).to_string(), col)
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if !clicks.is_empty() {
            let styles = crate::console::ConsoleStyles::new(self.repl_doc.clone(), PathBuf::new());
            for (line, col) in clicks {
                if let Some(oxide_terminal::LinkTarget::File { path, line, .. }) =
                    styles.link_at(&line, col)
                {
                    self.requests.borrow_mut().push(Request::OpenAt(
                        styles.resolve(&path),
                        line.map(|l| l.saturating_sub(1) as usize),
                    ));
                }
            }
        }
        // The Memory View's bytes (S14).
        if let Some(m) = s.memory.as_mut().filter(|m| m.fresh) {
            m.fresh = false;
            let m = m.clone();
            if let Some(g) = tree.get_mut::<MemoryGrid>(ids.memory_grid) {
                g.memory = m;
            }
            let f = tree.frame(ids.memory_grid);
            tree.invalidate(f);
        }
        // Its completions: offered, the list opened again for the text
        // they're for while the field's being typed in.
        if let Some((text, items)) = s.completions.take() {
            let any = !items.is_empty();
            *self.repl_completions.borrow_mut() = items;
            let current = tree
                .get_mut_quiet::<TextField>(ids.repl_field)
                .is_some_and(|f| f.text() == text);
            if any && current && tree.focused() == Some(ids.repl_field) {
                self.completions_armed.set(true);
                tree.perform_action(&actions::CODE_COMPLETION);
            }
        }
        if let Some(f) = tree.get_mut::<Frames>(ids.frames) {
            f.frames = s.frames.clone();
            f.selected = s.frame;
        }
        let message = match s.phase {
            Phase::Building => "Building…",
            Phase::Starting => "Starting…",
            Phase::Running => "Running",
            Phase::Stopped => "No variables",
            Phase::Ended => "The session has ended",
        };
        // Parallel Stacks (S22): every thread's stack merged, the shown
        // thread's outlined.
        let thread_ids: Vec<i64> = s.threads.iter().map(|t| t.id).collect();
        let boxes = parallel_stacks(&thread_ids, &s.all_stacks);
        if let Some(v) = tree.get_mut::<ParallelStacks>(ids.stacks) {
            v.boxes = boxes;
            v.names = s
                .threads
                .iter()
                .map(|t| {
                    let n = if t.name.is_empty() {
                        format!("Thread {}", t.id)
                    } else {
                        t.name.clone()
                    };
                    (t.id, n)
                })
                .collect();
            v.lens = s.all_stacks.iter().map(|(t, f)| (*t, f.len())).collect();
            v.current = s.thread;
        }
        let f = tree.frame(ids.stacks);
        tree.invalidate(f);
        // Separate Watches (S22): the watches and what's under them in
        // their tab, the rest here.
        let split = if self.layout.separate_watches {
            s.vars
                .iter()
                .enumerate()
                .filter(|(_, r)| r.depth == 0)
                .map(|(i, _)| i)
                .nth(s.watch_count)
                .unwrap_or(s.vars.len())
        } else {
            0
        };
        if let Some(v) = tree.get_mut::<Vars>(ids.vars) {
            v.rows = s.vars[split..].to_vec();
            v.offset = split;
            v.watches = if split > 0 { 0 } else { s.watch_count };
            v.message = message.into();
            v.selected = v.selected.filter(|&i| i < v.rows.len());
        }
        if let Some(v) = tree.get_mut::<Vars>(ids.watch_vars) {
            v.rows = s.vars[..split].to_vec();
            v.offset = 0;
            v.watches = if split > 0 { s.watch_count } else { 0 };
            v.message = if self.watches.is_empty() {
                "No watches: add one above".into()
            } else {
                message.into()
            };
            v.selected = v.selected.filter(|&i| i < v.rows.len());
        }
        // The thread picker: the threads, the shown one chosen.
        // Each with its state (S22): why the stopped one stopped, frozen,
        // or suspended with the rest.
        let stopped = s.phase == Phase::Stopped;
        let names: Vec<String> = s
            .threads
            .iter()
            .map(|t| {
                let name = if t.name.is_empty() {
                    format!("Thread {}", t.id)
                } else {
                    t.name.clone()
                };
                let state = if s.frozen.contains(&t.id) {
                    "Frozen".to_string()
                } else if !stopped {
                    "Running".into()
                } else if Some(t.id) == s.stopped_thread && !s.stop_reason.is_empty() {
                    let mut r = s.stop_reason.replace('_', " ");
                    if let Some(c) = r.get_mut(..1) {
                        c.make_ascii_uppercase();
                    }
                    r
                } else {
                    "Suspended".into()
                };
                format!("{name} · {state}")
            })
            .collect();
        let at = s
            .thread
            .and_then(|id| s.threads.iter().position(|t| t.id == id))
            .unwrap_or(0);
        if let Some(p) = tree.get_mut_quiet::<PopUpButton>(ids.threads)
            && (names != self.shown_threads || p.selected() != at)
        {
            self.shown_threads = names.clone();
            if let Some(p) = tree.get_mut::<PopUpButton>(ids.threads) {
                p.set_options(if names.is_empty() {
                    vec!["No threads".into()]
                } else {
                    names
                });
                p.set_selected(at);
            }
        }
        // The popups' trees, and their heights (up to ten rows).
        let fit = |tree: &mut WidgetTree, vars: WidgetId, rows: &[VarRow]| {
            if let Some(v) = tree.get_mut::<Vars>(vars) {
                v.rows = rows.to_vec();
                v.selected = v.selected.filter(|&i| i < v.rows.len());
            }
            if let Some(boxed) = tree
                .parent(vars)
                .and_then(|doc| tree.parent(doc))
                .and_then(|scroll| tree.parent(scroll))
                && let Some(p) = tree.get_mut::<Panel>(boxed)
            {
                p.style.size.height = Dimension::length(rows.len().clamp(1, 10) as f32 * ROW + 4.0);
            }
        };
        if let Some(e) = &self.eval {
            fit(tree, e.vars, &s.eval);
        }
        if let Some(h) = &self.hover {
            fit(tree, h.vars, &s.hover);
        }
        tree.set_needs_layout();
    }

    /// Row `row`'s menu at `at` in `vt`'s window (S14).
    fn show_row_menu(&mut self, main: &mut WidgetTree, vt: VarTree, row: usize, at: (f32, f32)) {
        use oxide_ui::kit::widgets::ContextMenu;
        if let Some(m) = self.row_menu.take() {
            let t = match m.win {
                Some(w) => main.window_tree(w),
                None => Some(&mut *main),
            };
            if let Some(t) = t {
                t.close_overlay(m.overlay);
            }
        }
        let entries = self.row_menu_entries(vt, row);
        let win = match vt {
            VarTree::Inspect(n) => self.inspects.iter().find(|w| w.n == n).map(|w| w.win),
            _ => None,
        };
        let t = match win {
            Some(w) => main.window_tree(w),
            None => Some(main),
        };
        let Some(t) = t else { return };
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let overlay = ContextMenu::show(t, entries, at, chosen.clone());
        self.row_menu = Some(RowMenu {
            overlay,
            chosen,
            tree: vt,
            row,
            win,
        });
    }

    /// The Inspect windows (S14): those closed let go, one asked for
    /// opened, and each one's tree kept up with its value.
    fn sync_inspects(&mut self, main: &mut WidgetTree) {
        let closes: Vec<u32> = self.inspect_closes.borrow_mut().drain(..).collect();
        for n in closes {
            if let Some(w) = self.inspects.iter().find(|w| w.n == n) {
                main.close_window(w.win);
            }
        }
        let mut gone = Vec::new();
        self.inspects.retain(|w| {
            let open = main.window(w.win).is_some();
            if !open {
                gone.push(w.n);
            }
            open
        });
        for s in &mut self.sessions {
            for n in &gone {
                s.inspect.remove(n);
            }
        }
        if let Some(n) = self.inspect_wanted.take() {
            self.open_inspect(main, n);
        }
        // An Evaluate window's expression changed (S22): evaluated again.
        for n in std::mem::take(&mut self.inspect_enters) {
            let Some(w) = self.inspects.iter().find(|w| w.n == n) else {
                continue;
            };
            let text = w
                .field
                .and_then(|f| {
                    main.window_tree(w.win)?
                        .get_mut_quiet::<TextField>(f)
                        .map(|t| t.text().trim().to_string())
                })
                .unwrap_or_default();
            if text.is_empty() {
                continue;
            }
            let session = w.session;
            if let Some(s) = self.sessions.iter_mut().find(|s| s.id == session) {
                s.inspect.insert(
                    n,
                    vec![VarRow::top(Variable {
                        name: text.clone(),
                        value: "…".into(),
                        evaluate_name: Some(text.clone()),
                        ..Default::default()
                    })],
                );
                if s.phase == Phase::Stopped {
                    let (id, r) = (s.frame_id(), s.refresh);
                    s.send(
                        "evaluate",
                        protocol::evaluate(&text, id, protocol::EvalContext::Watch),
                        Pending::InspectEval(n, r),
                    );
                }
                s.changed = true;
            }
        }
        for w in &self.inspects {
            let s = self.sessions.iter().find(|s| s.id == w.session);
            let rows = s
                .and_then(|s| s.inspect.get(&w.n))
                .cloned()
                .unwrap_or_default();
            let message = match s.map(|s| s.phase) {
                Some(Phase::Stopped) => "…",
                Some(Phase::Ended) | None => "The session has ended",
                _ => "Not available while the program runs",
            };
            let Some(t) = main.window_tree(w.win) else {
                continue;
            };
            let changed = t
                .get_mut_quiet::<Vars>(w.vars)
                .is_some_and(|v| v.rows != rows || v.message != message);
            if changed {
                if let Some(v) = t.get_mut::<Vars>(w.vars) {
                    v.rows = rows;
                    v.message = message.into();
                    v.selected = v.selected.filter(|&i| i < v.rows.len());
                }
                let f = t.frame(w.vars);
                t.invalidate(f);
                t.set_needs_layout();
            }
        }
    }

    /// Open Inspect window `n` (IntelliJ's `XInspectDialog`): a window of
    /// its own titled with the value's name, over the IDE (each next one a
    /// little lower and to the right), its tree the value's.
    fn open_inspect(&mut self, main: &mut WidgetTree, n: u32) {
        use oxide_ui::kit::{WindowSpec, WindowStyle};
        let Some(s) = self.sessions.iter().find(|s| s.inspect.contains_key(&n)) else {
            return;
        };
        let session = s.id;
        let name = s
            .inspect
            .get(&n)
            .and_then(|r| r.first())
            .map(|r| r.var.name.clone())
            .unwrap_or_default();
        let (ox, oy) = main.screen_origin();
        let size = main
            .root()
            .map(|r| main.frame(r))
            .map_or((1200.0, 800.0), |f| (f.w, f.h));
        let (w, h) = (460.0, 340.0);
        let k = self.inspects.len() as f32 * 24.0;
        let frame = Rect::new(
            ox + ((size.0 - w) / 2.0).max(0.0) + k,
            oy + ((size.1 - h) / 2.0).max(0.0) + k,
            w,
            h,
        );
        let win = main.open_window(
            WindowSpec {
                title: name.clone(),
                frame,
                min_size: (240.0, 160.0),
                style: WindowStyle::Titled {
                    title_bar: INSPECT_TITLE_BAR,
                    maximizable: true,
                },
            },
            InspectRoot {
                n,
                title: name.clone(),
                closes: self.inspect_closes.clone(),
            },
        );
        let Some(t) = main.window_tree(win) else {
            return;
        };
        let Some(root) = t.root() else { return };
        let body = t.add_child(
            root,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_grow: 1.0,
                min_size: oxide_ui::kit::taffy::Size {
                    width: LengthPercentageAuto::length(0.0),
                    height: LengthPercentageAuto::length(0.0),
                },
                ..Default::default()
            }),
        );
        // An Evaluate window (S22): its expression, Enter evaluating it
        // again.
        let field = self.evaluating.contains(&n).then(|| {
            let row = t.add_child(
                body,
                Keys {
                    enter: BoxKey::InspectEnter(n),
                    submit: None,
                    escape: None,
                    updown: None,
                    tab: None,
                    keys: self.keys.clone(),
                    style: Style {
                        flex_shrink: 0.0,
                        flex_direction: FlexDirection::Column,
                        padding: oxide_ui::kit::taffy::Rect {
                            left: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                            right: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                            top: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                            bottom: oxide_ui::kit::taffy::LengthPercentage::length(4.0),
                        },
                        ..Default::default()
                    },
                },
            );
            let mut f = TextField::new("An expression, then Enter");
            f.set_text(name.clone());
            t.add_child(row, f)
        });
        let (_, doc) = scroll_view(t, body, Style::default());
        let vars = t.add_child(
            doc,
            Vars {
                tree: VarTree::Inspect(n),
                offset: 0,
                value_x: Default::default(),
                watches: 0,
                rows: Vec::new(),
                selected: Some(0),
                message: "…".into(),
                requests: self.requests.clone(),
            },
        );
        t.set_focus(Some(vars));
        self.inspects.push(InspectWin {
            n,
            win,
            vars,
            field,
            session,
        });
    }

    /// What was entered in the console (tests).
    #[cfg(test)]
    pub fn history_for_tests(&self) -> &[String] {
        &self.history
    }

    /// Show view `i` (as clicking its tab does; tests).
    #[cfg(test)]
    pub fn select_view_for_tests(&self, i: usize) {
        *self.tab.borrow_mut() = i;
    }

    /// The console's input field and the views' tab bar (tests).
    #[cfg(test)]
    /// The Watches tab's tree, the Variables tree, the toolbar and the
    /// views' bar (tests).
    #[cfg(test)]
    pub fn layout_ids_for_tests(&self) -> Option<(WidgetId, WidgetId, WidgetId, WidgetId)> {
        let ids = (*self.ids.borrow())?;
        Some((ids.watch_vars, ids.vars, ids.toolbar, ids.bar))
    }

    /// A Vars tree's rows' names (tests).
    #[cfg(test)]
    pub fn var_rows_for_tests(&self, tree: &mut WidgetTree, id: WidgetId) -> Vec<String> {
        tree.get_mut_quiet::<Vars>(id)
            .map(|v| {
                v.rows
                    .iter()
                    .filter(|r| r.depth == 0)
                    .map(|r| r.var.name.clone())
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Every view the window could show (tests).
    #[cfg(test)]
    pub fn all_views_for_tests(&self) -> &[String] {
        &self.all_views
    }

    /// A More menu row chosen, as a click would (tests).
    #[cfg(test)]
    pub fn more_for_tests(&mut self, id: usize) -> Vec<Effect> {
        self.act(Request::MoreChosen(id))
    }

    pub fn repl_ids_for_tests(&self) -> Option<(WidgetId, WidgetId, WidgetId)> {
        self.ids
            .borrow()
            .map(|ids| (ids.repl_field, ids.repl, ids.bar))
    }

    /// The Disassembly view's tab widget (S14), made if it isn't open; and
    /// whether it's new (the workbench adds it as a tab).
    pub fn open_disassembly(&mut self, tree: &mut WidgetTree) -> (WidgetId, bool) {
        let session = self
            .disasm_for
            .take()
            .or_else(|| self.session().map(|s| s.id));
        if let Some(v) = &mut self.disasm
            && tree.contains(v.container)
        {
            if let Some(id) = session {
                v.session = id;
            }
            return (v.container, false);
        }
        let container = tree.add(Panel::new(Style {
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
        // A gutter for its breakpoints, with no line numbers (the
        // addresses are in the text, as CLion's).
        let mut e = EditorView::new("", None, Box::new(|_| Vec::new())).read_only();
        e.set_minimap(false);
        e.set_line_labels(Some(Rc::new(Vec::new())));
        let editor = tree.add_child(container, e);
        self.disasm = Some(DisasmView {
            container,
            editor,
            session: session.unwrap_or(0),
            lines: Vec::new(),
            ip: None,
        });
        (container, true)
    }

    /// Is `w` in the Disassembly view (its steps are by instruction)?
    pub fn in_disassembly(&self, tree: &WidgetTree, w: WidgetId) -> bool {
        self.disasm
            .as_ref()
            .is_some_and(|v| tree.is_descendant_or_self(w, v.container))
    }

    /// The Disassembly view each frame (S14): closed with its tab; its
    /// instructions when they come; the line execution is at; its
    /// instruction breakpoints; a click in its gutter adds or removes one.
    fn sync_disassembly(&mut self, tree: &mut WidgetTree) {
        let Some(v) = &mut self.disasm else { return };
        if !tree.contains(v.container) {
            let id = v.session;
            self.disasm = None;
            if let Some(s) = self.sessions.iter_mut().find(|s| s.id == id) {
                s.follow_disassembly = false;
            }
            return;
        }
        let s = self.sessions.iter_mut().find(|s| s.id == v.session);
        let stopped = s.as_ref().is_some_and(|s| s.phase == Phase::Stopped);
        if let Some(s) = s
            && let Some((ip, instructions)) = s.disassembly.take()
        {
            let (text, lines) = disassembly_text(&instructions);
            v.lines = lines;
            v.ip = protocol::address(&ip);
            if let Some(e) = tree.get_mut::<EditorView>(v.editor) {
                let len = e.buffer.len_chars();
                e.set_line_labels(Some(Rc::new(vec![String::new(); v.lines.len() + 1])));
                e.apply_edits_keeping_caret(vec![(0..len, text)]);
                e.buffer.mark_saved();
                if let Some(l) =
                    v.ip.and_then(|ip| v.lines.iter().position(|a| *a == Some(ip)))
                {
                    e.go_to(l as u32, 0);
                }
            }
        }
        let line =
            v.ip.filter(|_| stopped)
                .and_then(|ip| v.lines.iter().position(|a| *a == Some(ip)));
        let marks: Vec<BreakpointMark> = v
            .lines
            .iter()
            .enumerate()
            .filter_map(|(l, a)| {
                let a = (*a)?;
                self.address_breakpoints
                    .contains(&a)
                    .then_some(BreakpointMark {
                        id: a,
                        line: l,
                        kind: BreakpointKind::Line,
                    })
            })
            .collect();
        let mut toggles = Vec::new();
        if let Some(e) = tree.get_mut_quiet::<EditorView>(v.editor) {
            let mut rects = e.set_execution_line(line);
            rects.extend(e.set_breakpoints(marks));
            for l in e.take_gutter_clicks().into_iter().map(|c| c.line) {
                if let Some(Some(a)) = v.lines.get(l) {
                    toggles.push(*a);
                }
            }
            for r in rects {
                tree.invalidate(r);
            }
        }
        for a in toggles {
            self.requests
                .borrow_mut()
                .push(Request::ToggleAddressBreakpoint(a));
        }
    }

    /// Is the shown session's console ready for expressions (S14)?
    pub fn console_ready(&self) -> bool {
        self.session()
            .is_some_and(|s| s.adapter.console.is_some() && s.phase == Phase::Stopped)
    }

    /// The toolbar's More menu (IntelliJ's `TopToolbar3.Extra`), below
    /// its button.
    fn show_more(&mut self, tree: &mut WidgetTree, toolbar: WidgetId) {
        use oxide_ui::kit::widgets::{ContextMenu, MenuEntry, MenuRow};
        if let Some((m, _)) = self.more_menu.take()
            && tree.is_overlay(m)
        {
            tree.close_overlay(m);
            return;
        }
        let Some(r) = tree
            .get_mut_quiet::<IconBar>(toolbar)
            .map(|b| b.button_rect(MORE_BUTTON))
        else {
            return;
        };
        let stopped = self.stopped();
        let row = |title: &str, keys: &str, id: usize, icon: &Icon, on: bool| {
            let mut m = MenuRow::new(title, id).icon(icon);
            m.keys = keys.into();
            m.enabled = on;
            MenuEntry::Item(m)
        };
        let mut unmute = MenuRow::new("Unmute Breakpoints on Session Finish", MORE_UNMUTE_ON_STOP);
        if self.unmute_on_stop {
            unmute = unmute.icon(oxide_ui::icons::actions_checked());
        }
        let entries = vec![
            row(
                "Run to Cursor",
                "⌥F9",
                MORE_RUN_TO_CURSOR,
                oxide_ui::icons::run_to_cursor(),
                stopped,
            ),
            MenuEntry::Separator,
            row(
                "Show Execution Point",
                "⌥F10",
                MORE_EXECUTION_POINT,
                oxide_ui::icons::run_show_current_frame(),
                stopped,
            ),
            MenuEntry::Separator,
            row(
                "Evaluate Expression…",
                "⌥F8",
                MORE_EVALUATE,
                oxide_ui::icons::run_evaluate(),
                stopped,
            ),
            {
                let mut m = MenuRow::new("Show Disassembly", MORE_DISASSEMBLY);
                m.enabled = stopped && self.session().is_some_and(|s| s.can_disassemble);
                MenuEntry::Item(m)
            },
            MenuEntry::Separator,
            MenuEntry::Item(unmute),
        ];
        // Layout Settings and Toolbar (S22): what shows, ticked.
        let check = |title: &str, id: usize, on: bool| -> MenuEntry {
            let row = MenuRow::new(title, id);
            if on {
                row.icon(oxide_ui::icons::actions_checked()).into()
            } else {
                row.into()
            }
        };
        let mut layout: Vec<MenuEntry> = self
            .all_views
            .iter()
            .enumerate()
            .map(|(i, t)| check(t, MORE_VIEW + i, !self.layout.hidden_views.contains(t)))
            .collect();
        layout.push(check("Frames", MORE_FRAMES, !self.layout.hide_frames));
        layout.push(MenuEntry::Separator);
        layout.push(check(
            "Separate Watches",
            MORE_SEPARATE_WATCHES,
            self.layout.separate_watches,
        ));
        layout.push(MenuEntry::Separator);
        layout.push(MenuRow::new("Restore Default Layout", MORE_RESTORE_LAYOUT).into());
        let tools: Vec<MenuEntry> = TOOLBAR
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != MORE_BUTTON)
            .map(|(i, (_, title))| {
                let t = tool_title(title);
                check(
                    t,
                    MORE_TOOL + i,
                    !self.layout.hidden_tools.iter().any(|h| h == t),
                )
            })
            .collect();
        let mut entries = entries;
        entries.push(MenuEntry::Separator);
        entries.push(MenuRow::submenu("Layout Settings", layout).into());
        entries.push(MenuRow::submenu("Toolbar", tools).into());
        let chosen: Rc<std::cell::Cell<Option<usize>>> = Rc::default();
        let menu = ContextMenu::show(tree, entries, (r.x, r.y + r.h), chosen.clone());
        self.more_menu = Some((menu, chosen));
    }

    /// A tree in a popup: a fixed-width box with a scrolling tree.
    fn popup_tree(
        &self,
        tree: &mut WidgetTree,
        parent: WidgetId,
        kind: VarTree,
        width: f32,
    ) -> WidgetId {
        let boxed = tree.add_child(
            parent,
            Panel::new(Style {
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.0,
                size: oxide_ui::kit::taffy::Size {
                    width: Dimension::length(width),
                    height: Dimension::length(ROW + 4.0),
                },
                ..Default::default()
            }),
        );
        let (_, doc) = scroll_view(tree, boxed, Style::default());
        tree.add_child(
            doc,
            Vars {
                tree: kind,
                offset: 0,
                value_x: Default::default(),
                watches: 0,
                rows: Vec::new(),
                selected: None,
                message: "…".into(),
                requests: self.requests.clone(),
            },
        )
    }

    /// Evaluate Expression (⌥F8): a field (with `expr`, evaluated at once
    /// if any) and its result as a tree, below `anchor`.
    pub fn show_evaluate(&mut self, tree: &mut WidgetTree, anchor: Rect, expr: &str) {
        self.show_evaluate_in(tree, anchor, expr, false);
    }

    /// Evaluate in its mode (S22): an expression in a field, or a code
    /// fragment in a small editor (Enter a new line, ⌘Enter evaluates).
    fn show_evaluate_in(
        &mut self,
        tree: &mut WidgetTree,
        anchor: Rect,
        expr: &str,
        fragment: bool,
    ) {
        self.close_evaluate(tree);
        let overlay = tree.show_overlay(
            Popup::default(),
            anchor,
            OverlayOptions {
                placement: Placement::Below,
                gap: 2.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        let column = tree.add_child(
            overlay,
            Keys {
                enter: BoxKey::EvalEnter,
                submit: fragment.then_some(BoxKey::EvalEnter),
                escape: Some(BoxKey::EvalEscape),
                updown: None,
                tab: None,
                keys: self.keys.clone(),
                style: Style {
                    flex_direction: FlexDirection::Column,
                    gap: oxide_ui::kit::taffy::Size {
                        width: oxide_ui::kit::taffy::LengthPercentage::length(0.0),
                        height: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                    },
                    padding: oxide_ui::kit::taffy::Rect {
                        left: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                        right: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                        top: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                        bottom: oxide_ui::kit::taffy::LengthPercentage::length(6.0),
                    },
                    ..Default::default()
                },
            },
        );
        tree.add_child(
            column,
            Label::new(if fragment {
                "Evaluate Code Fragment  (⌘Enter: evaluate, Esc: close)"
            } else {
                "Evaluate Expression  (Enter: evaluate, Esc: close)"
            })
            .color(theme::TEXT_MUTED)
            .size(12.0),
        );
        let field = if fragment {
            // A small editor: several lines.
            let boxed = tree.add_child(
                column,
                Panel::new(Style {
                    flex_shrink: 0.0,
                    size: oxide_ui::kit::taffy::Size {
                        width: Dimension::length(520.0),
                        height: Dimension::length(110.0),
                    },
                    ..Default::default()
                })
                .focus_frame(),
            );
            let mut e = EditorView::new(expr, None, Box::new(|_| Vec::new()))
                .plain("")
                .no_scroll_past_end();
            e.set_minimap(false);
            tree.add_child(boxed, e)
        } else {
            let mut field = TextField::new("An expression").width(520.0);
            field.set_text(expr.to_string());
            tree.add_child(column, field)
        };
        let vars = self.popup_tree(tree, column, VarTree::Eval, 520.0);
        let footer = tree.add_child(
            column,
            Panel::new(Style {
                flex_direction: FlexDirection::Row,
                justify_content: oxide_ui::kit::taffy::JustifyContent::FLEX_END,
                ..Default::default()
            }),
        );
        // The field's text, an expression's or a fragment's.
        fn text_of(cx: &mut oxide_ui::kit::EventCx, f: WidgetId) -> String {
            if let Some(x) = cx.widget_mut_quiet::<TextField>(f) {
                return x.text().to_string();
            }
            cx.widget_mut_quiet::<EditorView>(f)
                .map(|e| e.buffer.text())
                .unwrap_or_default()
        }
        let (r, f) = (self.requests.clone(), field);
        tree.add_child(
            footer,
            Button::new(if fragment {
                "Expression Mode"
            } else {
                "Code Fragment Mode"
            })
            .on_click(move |_| r.borrow_mut().push(Request::EvalMode)),
        );
        let (r, f2) = (self.requests.clone(), f);
        tree.add_child(
            footer,
            Button::new("Open in Window").on_click(move |cx| {
                let s = text_of(cx, f2);
                r.borrow_mut().push(Request::EvaluateInWindow(s));
            }),
        );
        let (r, f3) = (self.requests.clone(), f);
        tree.add_child(
            footer,
            Button::new("Add to Watches").on_click(move |cx| {
                let s = text_of(cx, f3);
                r.borrow_mut().push(Request::AddWatch(s));
            }),
        );
        if fragment {
            let (r, f4) = (self.requests.clone(), f);
            tree.add_child(
                footer,
                Button::new("Evaluate").on_click(move |cx| {
                    let s = text_of(cx, f4);
                    r.borrow_mut().push(Request::Evaluate(s));
                }),
            );
        }
        tree.set_focus(Some(field));
        if let Some(s) = self.sessions.get_mut(self.current) {
            s.eval.clear();
        }
        if !expr.trim().is_empty() {
            self.requests
                .borrow_mut()
                .push(Request::Evaluate(expr.to_string()));
        }
        self.eval = Some(EvalPopup {
            overlay,
            field,
            vars,
            fragment,
            anchor,
        });
    }

    pub fn close_evaluate(&mut self, tree: &mut WidgetTree) {
        if let Some(e) = self.eval.take() {
            tree.close_overlay(e.overlay);
        }
    }

    /// A hovered expression's value: a tree below `anchor` (the word),
    /// until the mouse leaves it for another word.
    pub fn show_hover(
        &mut self,
        tree: &mut WidgetTree,
        anchor: Rect,
        editor: WidgetId,
        word: std::ops::Range<usize>,
    ) {
        self.close_hover(tree);
        let overlay = tree.show_overlay(
            Popup::default(),
            anchor,
            OverlayOptions {
                placement: Placement::Below,
                gap: 2.0,
                takes_keys_first: false,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        let vars = self.popup_tree(tree, overlay, VarTree::Hover, 460.0);
        self.hover = Some(HoverPopup {
            overlay,
            vars,
            editor,
            word,
            pinned: false,
        });
        if let Some(s) = self.sessions.get_mut(self.current) {
            s.changed = true;
        }
    }

    /// The hover popup is Quick Evaluate's (S19): it stays until
    /// dismissed (a click elsewhere, Escape, the program going on).
    pub fn pin_hover(&mut self) {
        if let Some(h) = &mut self.hover {
            h.pinned = true;
        }
    }

    pub fn hover_pinned(&self) -> bool {
        self.hover.as_ref().is_some_and(|h| h.pinned)
    }

    pub fn close_hover(&mut self, tree: &mut WidgetTree) {
        if let Some(h) = self.hover.take() {
            tree.close_overlay(h.overlay);
        }
    }

    /// The hover popup's editor and word, if one shows.
    pub fn hover_shown(&self) -> Option<(WidgetId, std::ops::Range<usize>, WidgetId)> {
        self.hover
            .as_ref()
            .map(|h| (h.editor, h.word.clone(), h.overlay))
    }

    /// Values at the ends of lines while stopped in `path` (D-179), as
    /// IntelliJ's: each local's value on the first line of the stopped
    /// function (from its name's line down to the execution line) that
    /// mentions it, several on a line side by side.
    /// Add an inline watch at `line` of `path` (S22): evaluated now if
    /// stopped, and at each stop.
    pub fn add_inline_watch(&mut self, path: &Path, line: usize, expr: &str) {
        let expr = expr.trim();
        if expr.is_empty() {
            return;
        }
        self.inline_watches.push(InlineWatch {
            path: path.to_path_buf(),
            line,
            expr: expr.to_string(),
        });
        self.inline_watches_changed();
    }

    /// Remove the inline watches at `line` of `path` (S22); whether any
    /// were.
    pub fn remove_inline_watches(&mut self, path: &Path, line: usize) -> bool {
        let before = self.inline_watches.len();
        self.inline_watches
            .retain(|w| !(w.path == path && w.line == line));
        let gone = self.inline_watches.len() != before;
        if gone {
            self.inline_watches_changed();
        }
        gone
    }

    /// The sessions take the list; a stopped one evaluates it again.
    fn inline_watches_changed(&mut self) {
        let exprs: Vec<String> = self.inline_watches.iter().map(|w| w.expr.clone()).collect();
        let watches = self.watches.clone();
        for s in &mut self.sessions {
            s.inline_exprs = exprs.clone();
            s.inline_watch_values.clear();
            if s.phase == Phase::Stopped {
                s.refresh_frame(&watches);
            }
            s.changed = true;
        }
    }

    /// The inline values in parts (S22): each local's, marked when it
    /// changed since the program last stopped in this function, then the
    /// file's inline watches at their lines.
    pub fn inline_value_parts(&self, path: &Path, text: &str) -> Vec<oxide_editor::DebugValue> {
        let Some(s) = self.session() else {
            return Vec::new();
        };
        if s.phase != Phase::Stopped {
            return Vec::new();
        }
        let mut out: Vec<oxide_editor::DebugValue> = Vec::new();
        if let Some((frame_path, line)) = s.place()
            && frame_path == path
        {
            let function = s.frame_function();
            let same = function == s.previous_function;
            for (l, parts) in inline_parts(text, line, &function, s.locals()) {
                out.push(oxide_editor::DebugValue {
                    line: l,
                    parts: parts
                        .into_iter()
                        .map(|(name, t)| {
                            let now = s.locals().find(|v| v.name == name).map(|v| v.value.clone());
                            let changed = same
                                && s.previous
                                    .get(&name)
                                    .is_some_and(|before| Some(before) != now.as_ref());
                            oxide_editor::ValuePart {
                                text: t,
                                expr: name,
                                changed,
                            }
                        })
                        .collect(),
                });
            }
        }
        // Inline watches (S22): wherever the program stopped.
        for (i, w) in self.inline_watches.iter().enumerate() {
            if w.path != path {
                continue;
            }
            let value = s
                .inline_watch_values
                .get(&i)
                .cloned()
                .unwrap_or_else(|| "…".into());
            let part = oxide_editor::ValuePart {
                text: format!("{} = {value}", w.expr),
                expr: w.expr.clone(),
                changed: false,
            };
            match out.iter_mut().find(|v| v.line == w.line) {
                Some(v) => v.parts.push(part),
                None => out.push(oxide_editor::DebugValue {
                    line: w.line,
                    parts: vec![part],
                }),
            }
        }
        out.sort_by_key(|v| v.line);
        out
    }

    pub fn inline_values(&self, path: &Path, text: &str) -> Vec<(usize, String)> {
        let Some(s) = self.session() else {
            return Vec::new();
        };
        if s.phase != Phase::Stopped {
            return Vec::new();
        }
        let Some((frame_path, line)) = s.place() else {
            return Vec::new();
        };
        if frame_path != path {
            return Vec::new();
        }
        let function = s
            .frames
            .get(s.frame)
            .map(|f| frame_label(f).0)
            .and_then(|l| l.split(':').next().map(str::to_string))
            .unwrap_or_default();
        inline_values(text, line, &function, s.locals())
    }

    /// A layout change made from the window's menus (S22), for the
    /// workbench to keep in the settings.
    pub fn take_layout_change(&mut self) -> Option<Layout> {
        self.layout_changed.take()
    }

    /// Whether `pos` (window points) is over the watches (S22): the
    /// Variables tree or the watch field, shown; text dropped there is
    /// added as a watch.
    pub fn over_watches(&self, tree: &WidgetTree, pos: (f32, f32)) -> bool {
        let Some(ids) = *self.ids.borrow() else {
            return false;
        };
        // Shown: neither it nor what holds it hidden (another view's tab,
        // the window closed).
        let shown = |mut w: WidgetId| loop {
            if tree.is_hidden(w) {
                return false;
            }
            match tree.parent(w) {
                Some(p) => w = p,
                None => return true,
            }
        };
        [ids.vars, ids.watch, ids.watch_vars, ids.watch2]
            .into_iter()
            .any(|w| {
                let f = tree.frame(w);
                shown(w)
                    && f.w > 0.0
                    && pos.0 >= f.x
                    && pos.0 < f.x + f.w
                    && pos.1 >= f.y
                    && pos.1 < f.y + f.h
            })
    }

    /// Run to Cursor: a temporary breakpoint at `line` of `path` (unless
    /// one is there), then on.
    pub fn run_to(&mut self, path: &Path, line: usize) {
        if self.breakpoints.at(path, line).is_none() {
            self.breakpoints.add(path, line, true);
            self.breakpoints_changed(path);
        }
        self.requests.borrow_mut().push(Request::Resume);
    }

    /// Stopped (anywhere): Run to Cursor's breakpoint has done its work,
    /// and a forced step's breakpoints are back (S19).
    pub fn stopped_anywhere(&mut self) {
        let files = self.breakpoints.drop_temporary();
        if std::mem::take(&mut self.forcing) {
            for i in 0..self.sessions.len() {
                self.send_all_breakpoints(i);
            }
        } else {
            for path in files {
                self.breakpoints_changed(&path);
            }
        }
    }

    /// The Debugger page's settings (S19): values in hex or not, shown
    /// again at once in a stopped session.
    pub fn set_prefs(&mut self, prefs: Prefs) {
        let hex_changed = prefs.hex != self.prefs.hex;
        self.prefs = prefs;
        if hex_changed {
            let watches = self.watches.clone();
            for s in &mut self.sessions {
                s.hex = prefs.hex;
                if s.phase == Phase::Stopped {
                    s.refresh_frame(&watches);
                    s.changed = true;
                }
            }
        }
    }

    /// Force Step Over and Force Run to Cursor (S19, IntelliJ's): the
    /// breakpoints are left out until the program stops again, so it
    /// stops only where asked. `to`: Run to Cursor's place; else a step
    /// over.
    pub fn force(&mut self, to: Option<(&Path, usize)>) {
        if !self.stopped() {
            return;
        }
        self.forcing = true;
        if let Some((path, line)) = to {
            self.breakpoints.add(path, line, true);
        }
        let i = self.current;
        self.send_all_breakpoints(i);
        self.requests.borrow_mut().push(if to.is_some() {
            Request::Resume
        } else {
            Request::StepOver
        });
    }

    /// Changes when the inline values could: the stop, the frame, the
    /// locals' values.
    pub fn values_version(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        if let Some(s) = self.session() {
            (s.id, s.refresh, s.frame).hash(&mut h);
            for v in s.locals() {
                (&v.name, &v.value).hash(&mut h);
            }
            // The inline watches (S22), and their values.
            for w in &self.inline_watches {
                (&w.path, w.line, &w.expr).hash(&mut h);
            }
            let mut ws: Vec<_> = s.inline_watch_values.iter().collect();
            ws.sort();
            ws.hash(&mut h);
        }
        h.finish()
    }

    /// The selected frame's function's name, while stopped.
    pub fn stopped_function(&self) -> Option<String> {
        let s = self.session().filter(|s| s.phase == Phase::Stopped)?;
        s.frames.get(s.frame).map(|f| f.name.clone())
    }

    /// The selected frame's place, while stopped.
    pub fn stopped_at(&self) -> Option<(PathBuf, usize)> {
        self.session()
            .filter(|s| s.phase == Phase::Stopped)
            .and_then(|s| s.place())
    }

    /// Ask for something as the window's buttons do (menu items, keys).
    pub fn push_request(&self, r: Request) {
        self.requests.borrow_mut().push(r);
    }

    /// The window's requests since the last frame.
    pub fn take_requests(&self) -> Vec<Request> {
        self.requests.borrow_mut().drain(..).collect()
    }
}

/// Where `name` is first mentioned in the stopped `function` (from its
/// line down to `line`, as inline values look): a local's declaration, for
/// Jump to Source (S14). 0-based line and character column.
pub fn first_mention(
    text: &str,
    line: usize,
    function: &str,
    name: &str,
) -> Option<(usize, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    if line >= lines.len() || name.is_empty() {
        return None;
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let word_at = |l: &str, w: &str| {
        l.match_indices(w).find_map(|(i, _)| {
            let before = l[..i].chars().next_back();
            let after = l[i + w.len()..].chars().next();
            (!before.is_some_and(is_word) && !after.is_some_and(is_word)).then_some(i)
        })
    };
    let short = function.rsplit("::").next().unwrap_or(function);
    let short = short.split(['<', '{', '(']).next().unwrap_or(short);
    let short = short.rsplit('.').next().unwrap_or(short);
    let start = (!short.is_empty())
        .then(|| {
            (0..=line)
                .rev()
                .take(400)
                .find(|&i| word_at(lines[i], short).is_some())
        })
        .flatten()
        .unwrap_or(line.saturating_sub(200));
    (start..=line).find_map(|i| {
        let at = word_at(lines[i], name)?;
        Some((i, lines[i][..at].chars().count()))
    })
}

/// A type as debuggers name it (`&mut alloc::vec::Vec<app::Todo>`,
/// `struct Point *`, `std::string`): its declaration's name and the path
/// before it (`Vec`, `alloc::vec`), for Jump to Type Source (S14).
pub fn type_name(ty: &str) -> (String, String) {
    let mut t = ty.trim();
    // References, pointers and keywords around it.
    loop {
        let before = t;
        for p in [
            "&mut ", "&", "*const ", "*mut ", "const ", "struct ", "class ", "enum ", "union ",
            "dyn ", "impl ",
        ] {
            if let Some(rest) = t.strip_prefix(p) {
                t = rest.trim_start();
            }
        }
        t = t.trim_end_matches(['*', '&', ' ']);
        if t == before {
            break;
        }
    }
    // Generic arguments and array sizes after the name.
    let end = t.find(['<', '[', '(']).unwrap_or(t.len());
    let path = t[..end].trim();
    let sep = if path.contains("::") { "::" } else { "." };
    match path.rsplit_once(sep) {
        Some((before, name)) => (name.to_string(), before.to_string()),
        None => (path.to_string(), String::new()),
    }
}

/// Inline values for `locals` in `text` stopped at `line` in `function`
/// (its last name segment): searched from the function's line (the
/// nearest one above naming it, else 200 lines up) to `line`.
/// Each local's value on the first line between the function's start and
/// `line` that mentions it: (line, its (name, `name: value`) parts).
type LineParts = Vec<(usize, Vec<(String, String)>)>;

fn inline_parts<'a>(
    text: &str,
    line: usize,
    function: &str,
    locals: impl Iterator<Item = &'a Variable>,
) -> LineParts {
    let lines: Vec<&str> = text.lines().collect();
    if line >= lines.len() {
        return Vec::new();
    }
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    let has_word = |l: &str, w: &str| {
        l.match_indices(w).any(|(i, _)| {
            let before = l[..i].chars().next_back();
            let after = l[i + w.len()..].chars().next();
            !before.is_some_and(is_word) && !after.is_some_and(is_word)
        })
    };
    // Its last segment: `app::tests::adds`, `main.greet`,
    // `Shop.Program.Main()` (D-458: dotted names, and parameters, too).
    let short = function.rsplit("::").next().unwrap_or(function);
    let short = short.split(['<', '{', '(']).next().unwrap_or(short);
    let short = short.rsplit('.').next().unwrap_or(short);
    let start = (!short.is_empty())
        .then(|| {
            (0..=line)
                .rev()
                .take(400)
                .find(|&i| has_word(lines[i], short))
        })
        .flatten()
        .unwrap_or(line.saturating_sub(200));
    let mut by_line: std::collections::BTreeMap<usize, Vec<(String, String)>> = Default::default();
    for v in locals {
        if v.name.is_empty() || !v.name.chars().all(is_word) {
            continue;
        }
        let Some(at) = (start..=line).find(|&i| has_word(lines[i], &v.name)) else {
            continue;
        };
        let mut value: String = v.value.chars().take(60).collect();
        if v.value.chars().count() > 60 {
            value.push('…');
        }
        by_line
            .entry(at)
            .or_default()
            .push((v.name.clone(), format!("{}: {value}", v.name)));
    }
    by_line.into_iter().collect()
}

/// [`inline_parts`] as one text a line.
fn inline_values<'a>(
    text: &str,
    line: usize,
    function: &str,
    locals: impl Iterator<Item = &'a Variable>,
) -> Vec<(usize, String)> {
    inline_parts(text, line, function, locals)
        .into_iter()
        .map(|(l, vs)| {
            let t: Vec<String> = vs.into_iter().map(|(_, t)| t).collect();
            (l, t.join("   "))
        })
        .collect()
}

#[cfg(test)]
#[path = "debug_tests.rs"]
pub(crate) mod session_tests;

#[cfg(test)]
mod tests {
    use super::*;

    /// Parallel Stacks (S22): stacks sharing outer frames share a box,
    /// branching where they part; another thread's stack apart.
    #[test]
    fn stacks_merge_where_they_share_frames() {
        let f = |name: &str| StackFrame {
            name: name.into(),
            ..Default::default()
        };
        let stacks: HashMap<i64, Vec<StackFrame>> = [
            (1, vec![f("app::work_a"), f("app::run"), f("app::main")]),
            (2, vec![f("app::work_b"), f("app::run"), f("app::main")]),
            (
                3,
                vec![f("app::tick"), f("app::loop_"), f("std::thread::start")],
            ),
        ]
        .into();
        let boxes = parallel_stacks(&[1, 2, 3], &stacks);
        let labels = |b: &StackBox| b.frames.iter().map(|(l, _)| l.clone()).collect::<Vec<_>>();
        assert_eq!(boxes.len(), 4, "{boxes:?}");
        assert_eq!(labels(&boxes[0]), ["main", "run"]);
        assert_eq!(boxes[0].threads, [1, 2]);
        let kids: Vec<Vec<String>> = boxes[0]
            .children
            .iter()
            .map(|&c| labels(&boxes[c]))
            .collect();
        assert_eq!(
            kids,
            [vec!["work_a".to_string()], vec!["work_b".to_string()]]
        );
        let child = &boxes[boxes[0].children[1]];
        assert_eq!(
            (child.threads.clone(), child.frames[0].1),
            (vec![2], 2),
            "depth 2"
        );
        let other = boxes.iter().find(|b| b.threads == [3]).unwrap();
        assert_eq!(labels(other), ["start", "loop_", "tick"]);
    }

    /// Parallel Stacks' view (S22): boxes laid out without overlapping,
    /// children under their box; a frame row clicked chooses that frame of
    /// the shown thread (else the box's first).
    #[test]
    fn parallel_stacks_lay_out_and_choose() {
        use oxide_ui::kit::widgets::Panel;
        let f = |name: &str| StackFrame {
            name: name.into(),
            ..Default::default()
        };
        let stacks: HashMap<i64, Vec<StackFrame>> = [
            (1, vec![f("app::work_a"), f("app::run"), f("app::main")]),
            (2, vec![f("app::work_b"), f("app::run"), f("app::main")]),
        ]
        .into();
        let requests: Requests = Rc::default();
        let mut tree = WidgetTree::new();
        let root = tree.add(Panel::new(Style::default()));
        tree.set_root(root);
        let id = tree.add_child(
            root,
            ParallelStacks {
                boxes: parallel_stacks(&[1, 2], &stacks),
                names: HashMap::new(),
                lens: stacks.iter().map(|(t, f)| (*t, f.len())).collect(),
                current: Some(2),
                requests: requests.clone(),
                rects: Vec::new(),
            },
        );
        let mut text = oxide_render::TextSystem::new();
        tree.layout((1200.0, 800.0), 1.0, &mut text);
        let mut scene = oxide_render::Scene::new(1.0);
        tree.paint(&mut scene, &mut text);
        let rects = tree
            .get_mut_quiet::<ParallelStacks>(id)
            .unwrap()
            .rects
            .clone();
        assert_eq!(rects.len(), 3);
        let (top, a, b) = (rects[0], rects[1], rects[2]);
        assert!(a.y + a.h < top.y && b.y + b.h < top.y, "children above it");
        assert!(a.x + a.w <= b.x, "side by side");
        // `run` in the shared box (its first row, the innermost first):
        // thread 2's frame 1.
        let at = (top.x + 20.0, top.y + 4.0 + PS_ROW + 4.0);
        tree.mouse_down(at, winit::event::MouseButton::Left, 1);
        assert_eq!(*requests.borrow(), [Request::StackFrameOf(2, 1)]);
    }

    /// Breakpoints dragged (S22): moved, or copied with their settings;
    /// never onto another; their description and group kept.
    #[test]
    fn breakpoints_move_copy_and_keep_their_notes() {
        let root = Path::new("/p");
        let f = root.join("a.rs");
        let mut bps = Breakpoints::default();
        let id = bps.add(&f, 3, false);
        bps.add(&f, 9, false);
        if let Some(b) = bps.get_mut(id) {
            b.condition = Some("x > 1".into());
            b.description = "the parser".into();
            b.group = "Parsing".into();
        }
        assert!(!bps.move_to(&f, 3, 9, false), "onto another");
        assert!(bps.move_to(&f, 3, 5, false));
        assert!(bps.at(&f, 3).is_none() && bps.at(&f, 5).is_some());
        assert!(bps.move_to(&f, 5, 7, true));
        let copy = bps.at(&f, 7).unwrap();
        assert_eq!(copy.condition.as_deref(), Some("x > 1"));
        assert_ne!(copy.id, id);
        assert!(bps.at(&f, 5).is_some(), "the original stays");
        let json = bps.to_json(root);
        let mut back = Breakpoints::default();
        back.load(&json, root);
        let b = back.at(&f, 5).unwrap();
        assert_eq!(
            (b.description.as_str(), b.group.as_str()),
            ("the parser", "Parsing")
        );
        assert_eq!(back.at(&f, 9).unwrap().group, "");
    }

    #[test]
    fn inline_values_go_where_each_local_first_shows_in_the_function() {
        let text = "fn other() {\n    let count = 9;\n}\n\nfn adds() {\n    let tags = vec![1];\n    let count = tags.len();\n    let counted = count;\n    assert_eq!(count, 1);\n}\n";
        let var = |name: &str, value: &str| Variable {
            name: name.into(),
            value: value.into(),
            ty: None,
            variables_reference: 0,
            ..Default::default()
        };
        let locals = [var("tags", "size=1"), var("count", "1"), var("unset", "?")];
        let values = inline_values(text, 8, "app::tests::adds", locals.iter());
        assert_eq!(
            values,
            [(5, "tags: size=1".to_string()), (6, "count: 1".to_string())],
            "from the function's own line, not the other one's `count`; `counted` isn't `count`"
        );
        // A dotted name with its parameters (C#'s, D-458): not from a
        // comment above that mentions a local.
        let cs = "/// An order.\nclass Program\n{\n    static void Main()\n    {\n        var order = new Order();\n        order.Add();\n    }\n}\n";
        let order = [var("order", "{Shop.Order}")];
        assert_eq!(
            inline_values(cs, 6, "Shop.Program.Main()", order.iter()),
            [(5, "order: {Shop.Order}".to_string())]
        );
        let long = [var("tags", &"x".repeat(80))];
        let v = inline_values(text, 8, "adds", long.iter());
        assert!(v[0].1.ends_with('…') && v[0].1.chars().count() < 70);
    }

    #[test]
    fn frames_show_the_function_its_line_and_file() {
        let f = |name: &str, path: Option<&str>| StackFrame {
            id: 1,
            name: name.into(),
            path: path.map(PathBuf::from),
            line: 45,
            column: 1,
            ..Default::default()
        };
        let l = frame_label(&f(
            "axum_service::models::tests::todo_keeps_its_tags",
            Some("/p/src/models.rs"),
        ));
        assert_eq!(l, ("todo_keeps_its_tags:45".into(), ", models.rs".into()));
        let l = frame_label(&f("app::run::{closure#0}", Some("/p/src/run.rs")));
        assert_eq!(l.0, "run::{closure#0}:45");
        let l = frame_label(&f("core::ops::function::FnOnce::call_once<fn()>", None));
        assert_eq!(l.0, "call_once<fn()>");
        let l = frame_label(&f("<T as core::Foo>::bar", None));
        assert_eq!(
            l.0, "<T as core::Foo>::bar",
            "a name starting with generics stays"
        );
    }

    #[test]
    fn breakpoints_toggle_follow_edits_and_go_to_the_adapter_one_based() {
        let mut b = Breakpoints::default();
        let p = Path::new("/p/src/main.rs");
        assert!(b.toggle(p, 4));
        assert!(b.toggle(p, 9));
        assert!(!b.toggle(p, 4), "toggled off");
        let marks = b.marks(p);
        assert_eq!(marks.len(), 1);
        assert_eq!(marks[0].kind, BreakpointKind::Line);
        // The editor moved it down two lines.
        let moved = vec![BreakpointMark {
            line: 11,
            ..marks[0].clone()
        }];
        assert!(b.follow(p, &moved));
        let (ids, bps) = b.source(p, false);
        assert_eq!(ids, [marks[0].id]);
        assert_eq!(bps[0].line, 12, "1-based on the wire");
        b.list[0].condition = Some("x > 3".into());
        assert_eq!(b.marks(p)[0].kind, BreakpointKind::Conditional);
        b.list[0].enabled = false;
        assert!(b.source(p, false).1.is_empty(), "disabled ones aren't sent");
    }

    /// Set Value's target is the row's parent: the row one level out above
    /// it, or the locals scope for a top-level one (D-476).
    #[test]
    fn a_value_is_set_in_its_parent() {
        let row = |depth, r| VarRow {
            depth,
            var: Variable {
                name: "v".into(),
                value: "1".into(),
                ty: None,
                variables_reference: r,
                ..Default::default()
            },
            expanded: false,
        };
        let rows = [row(0, 0), row(0, 7), row(1, 9), row(2, 0), row(1, 0)];
        assert_eq!(parent_ref(&rows, 0, 3), 3, "a local");
        assert_eq!(parent_ref(&rows, 2, 3), 7);
        assert_eq!(parent_ref(&rows, 3, 3), 9);
        assert_eq!(parent_ref(&rows, 4, 3), 7, "past a deeper row");
    }
}
