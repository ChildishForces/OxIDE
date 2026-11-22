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
use oxide_render::{Color, Icon, Quad, Rect, SpanStyle};
use oxide_ui::Waker;
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentageAuto, Style};
use oxide_ui::kit::widgets::{Panel, TabBar, TabItem, scroll_view, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;
use serde_json::{Value, json};

use crate::profile::DebugPlan;
use crate::{Anchor, ToolWindow};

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
/// Run ▸ Toggle Line Breakpoint (⌘F8).
pub const TOGGLE_BREAKPOINT: Action = Action::new("debug.toggleBreakpoint");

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
}

impl Breakpoint {
    fn kind(&self) -> BreakpointKind {
        if !self.enabled {
            BreakpointKind::Disabled
        } else if self.verified == Some(false) {
            BreakpointKind::Unverified
        } else if self.log.is_some() {
            BreakpointKind::Log
        } else if self.condition.is_some() || self.hit.is_some() {
            BreakpointKind::Conditional
        } else {
            BreakpointKind::Line
        }
    }
}

#[derive(Default)]
pub struct Breakpoints {
    pub list: Vec<Breakpoint>,
    next: u64,
}

impl Breakpoints {
    /// Add one at `line` of `path`, or remove the one there. Returns
    /// whether it was added.
    pub fn toggle(&mut self, path: &Path, line: usize) -> bool {
        if let Some(i) = self
            .list
            .iter()
            .position(|b| b.path == path && b.line == line)
        {
            self.list.remove(i);
            return false;
        }
        self.next += 1;
        self.list.push(Breakpoint {
            id: self.next,
            path: path.to_path_buf(),
            line,
            condition: None,
            hit: None,
            log: None,
            enabled: true,
            verified: None,
        });
        true
    }

    /// The editor's marks for `path`.
    pub fn marks(&self, path: &Path) -> Vec<BreakpointMark> {
        self.list
            .iter()
            .filter(|b| b.path == path)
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

    /// `path`'s breakpoints for the adapter (enabled ones; 1-based).
    fn source(&self, path: &Path) -> (Vec<u64>, Vec<SourceBreakpoint>) {
        self.list
            .iter()
            .filter(|b| b.path == path && b.enabled)
            .map(|b| {
                (
                    b.id,
                    SourceBreakpoint {
                        line: b.line as u32 + 1,
                        condition: b.condition.clone(),
                        hit_condition: b.hit.clone(),
                        log_message: b.log.clone(),
                    },
                )
            })
            .unzip()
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
    Scopes,
    /// Children for the row with this reference (`None`: the top level).
    Variables(Option<i64>),
    Other,
}

/// A row of the variables tree.
#[derive(Clone, Debug, PartialEq)]
pub struct VarRow {
    pub depth: usize,
    pub var: Variable,
    pub expanded: bool,
}

/// The adapter to start: its executable, `adapterID`, and the language's
/// part of `launch`.
pub struct AdapterSpec {
    pub command: String,
    pub adapter_id: &'static str,
    pub launch: Value,
}

pub struct Session {
    pub name: String,
    pub phase: Phase,
    /// Text for the Console tab, and how much of it is shown.
    pub console: String,
    build: Option<Receiver<BuildMsg>>,
    adapter: AdapterSpec,
    client: Option<DapClient>,
    pending: HashMap<u64, Pending>,
    launch_args: Option<Value>,
    pub thread: Option<i64>,
    pub frames: Vec<StackFrame>,
    pub frame: usize,
    pub vars: Vec<VarRow>,
    /// The frames or variables changed: the window redraws them.
    pub changed: bool,
}

/// What a session asks of the workbench.
#[derive(Debug, PartialEq)]
pub enum Effect {
    /// Show this place (stopped there, or a frame chosen); 0-based line.
    Show(PathBuf, usize),
    /// Execution moved on: no current line.
    Resumed,
    Notice(String),
    /// The session ended.
    Ended,
}

impl Session {
    fn new(name: String, adapter: AdapterSpec) -> Self {
        Self {
            name,
            phase: Phase::Building,
            console: String::new(),
            build: None,
            adapter,
            client: None,
            pending: HashMap::new(),
            launch_args: None,
            thread: None,
            frames: Vec::new(),
            frame: 0,
            vars: Vec::new(),
            changed: true,
        }
    }

    fn send(&mut self, command: &str, args: Value, what: Pending) {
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

    /// The selected frame's place.
    pub fn place(&self) -> Option<(PathBuf, usize)> {
        let f = self.frames.get(self.frame)?;
        Some((f.path.clone()?, f.line.saturating_sub(1) as usize))
    }

    /// A thread to act on.
    fn thread_id(&self) -> i64 {
        self.thread.unwrap_or(0)
    }
}

// ── The Debug tool window's widgets ─────────────────────────────────────

const ROW: f32 = 22.0;

/// What the window's controls ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Resume,
    Pause,
    Stop,
    StepOver,
    StepInto,
    StepOut,
    Frame(usize),
    /// Expand or collapse a variables row.
    Toggle(usize),
}

type Requests = Rc<RefCell<Vec<Request>>>;

/// The toolbar: icon buttons with tooltips.
struct Toolbar {
    buttons: Vec<(Icon, Request, &'static str)>,
    hover: Option<usize>,
    left: f32,
    requests: Requests,
}

const BTN: f32 = 26.0;

impl Widget for Toolbar {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(BTN + 4.0),
            },
            ..Default::default()
        }
    }

    fn tooltip(&self, pos: (f32, f32)) -> Option<String> {
        let i = ((pos.0 - self.left - 6.0) / BTN).floor();
        (i >= 0.0)
            .then(|| self.buttons.get(i as usize).map(|b| b.2.to_string()))
            .flatten()
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        self.left = b.x;
        for (i, (icon, _, _)) in self.buttons.iter().enumerate() {
            let r = Rect::new(b.x + 6.0 + i as f32 * BTN, b.y + 2.0, BTN - 2.0, BTN - 2.0);
            if self.hover == Some(i) {
                cx.scene
                    .quad(Quad::fill(r, Color::hex(0x393b40)).rounded(4.0));
            }
            cx.text.paint_icon(
                cx.scene,
                icon,
                (r.x + (r.w - 16.0) / 2.0, r.y + (r.h - 16.0) / 2.0),
                16.0,
                1.0,
            );
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        let b = cx.bounds();
        let at = |x: f32| {
            let i = ((x - b.x - 6.0) / BTN).floor();
            (i >= 0.0 && (i as usize) < self.buttons.len()).then_some(i as usize)
        };
        match event {
            Event::MouseMoved { pos } => {
                let h = at(pos.0);
                if h != self.hover {
                    self.hover = h;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                if self.hover.take().is_some() {
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = at(pos.0) {
                    self.requests.borrow_mut().push(self.buttons[i].1);
                }
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Toolbar);
        cx.node.set_label("Debug");
    }

    oxide_ui::impl_as_any!();
}

/// The stack: a frame per row, its function and place.
struct Frames {
    frames: Vec<StackFrame>,
    selected: usize,
    /// Where it was drawn (window px), for tooltips.
    top: f32,
    requests: Requests,
}

/// The variables: a tree of name = value, expandable rows chevroned.
struct Vars {
    rows: Vec<VarRow>,
    selected: Option<usize>,
    message: String,
    requests: Requests,
}

/// A frame as IntelliJ shows it: the function's own name (with its line,
/// if it has source), then the file.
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
        (100.0, self.frames.len().max(1) as f32 * ROW)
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
                .shape_line("Not stopped", &[], theme::TEXT_MUTED, &style, s);
            cx.text.paint_line(cx.scene, &l, (b.x + 10.0, b.y + 4.0));
            return;
        }
        for (i, f) in self.frames.iter().enumerate() {
            let y = b.y + i as f32 * ROW;
            if i == self.selected {
                cx.scene.quad(
                    Quad::fill(Rect::new(b.x + 2.0, y, b.w - 4.0, ROW), theme::SELECTION)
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
                            color: muted,
                            ..Default::default()
                        },
                    ),
                    (
                        name.len()..text.len(),
                        SpanStyle {
                            color: theme::UI_TEXT_SECONDARY,
                            ..Default::default()
                        },
                    ),
                ],
                theme::UI_TEXT,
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
            Event::MouseDown { pos, .. } => {
                let i = ((pos.1 - cx.bounds().y) / ROW).floor();
                if i >= 0.0 && (i as usize) < self.frames.len() {
                    self.requests.borrow_mut().push(Request::Frame(i as usize));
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
        let to = if *action == actions::MOVE_DOWN {
            (self.selected + 1).min(n - 1)
        } else if *action == actions::MOVE_UP {
            self.selected.saturating_sub(1)
        } else {
            return false;
        };
        self.requests.borrow_mut().push(Request::Frame(to));
        true
    }

    fn validate(&self, action: &Action) -> bool {
        *action == actions::MOVE_DOWN || *action == actions::MOVE_UP
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::List);
        cx.node.set_label("Frames");
    }

    oxide_ui::impl_as_any!();
}

impl Widget for Vars {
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
        (100.0, self.rows.len().max(1) as f32 * ROW)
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
                .shape_line(&self.message, &[], theme::TEXT_MUTED, &style, s);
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
                    Quad::fill(Rect::new(b.x + 2.0, y, b.w - 4.0, ROW), theme::SELECTION)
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
            let ty = r
                .var
                .ty
                .clone()
                .map(|t| format!("  {t}"))
                .unwrap_or_default();
            // A scope (Globals, Registers) is just its name.
            let text = if r.var.value.is_empty() && r.var.ty.is_none() {
                name.clone()
            } else {
                format!("{name} = {}{ty}", r.var.value)
            };
            let value_at = (name.len() + 3).min(text.len());
            let ty_at = text.len() - ty.len().min(text.len() - value_at);
            let l = cx.text.shape_line_styled(
                &text,
                &[
                    (
                        0..name.len(),
                        SpanStyle {
                            color: Color::hex(0xc77dbb),
                            ..Default::default()
                        },
                    ),
                    (
                        value_at..ty_at,
                        SpanStyle {
                            color: theme::UI_TEXT,
                            ..Default::default()
                        },
                    ),
                    (
                        ty_at..text.len(),
                        SpanStyle {
                            color: theme::UI_TEXT_SECONDARY,
                            ..Default::default()
                        },
                    ),
                ],
                theme::UI_TEXT_SECONDARY,
                &style,
                s,
            );
            cx.scene.push_clip(Rect::new(b.x, y, b.w, ROW));
            cx.text
                .paint_line(cx.scene, &l, (x + 18.0, y + (ROW - l.height / s) / 2.0));
            cx.scene.pop_clip();
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown {
                pos, click_count, ..
            } => {
                let i = ((pos.1 - cx.bounds().y) / ROW).floor();
                if i >= 0.0 && (i as usize) < self.rows.len() {
                    let i = i as usize;
                    let me = cx.id();
                    cx.focus(me);
                    self.selected = Some(i);
                    let chevron_x = cx.bounds().x + 8.0 + self.rows[i].depth as f32 * 16.0 + 18.0;
                    if pos.0 < chevron_x || *click_count == 2 {
                        self.requests.borrow_mut().push(Request::Toggle(i));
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
                self.requests.borrow_mut().push(Request::Toggle(i));
            }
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
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Tree);
        cx.node.set_label("Variables");
    }

    oxide_ui::impl_as_any!();
}

#[derive(Clone, Copy)]
struct Ids {
    bar: WidgetId,
    frames: WidgetId,
    vars: WidgetId,
    console: WidgetId,
    debugger: WidgetId,
}

/// The debugger: breakpoints, the session, the Debug window.
#[derive(Default)]
pub struct Debug {
    pub breakpoints: Breakpoints,
    pub session: Option<Session>,
    requests: Requests,
    ids: Rc<RefCell<Option<Ids>>>,
    /// The Debug window's tab: 0 the debugger, 1 the Console.
    tab: Rc<RefCell<usize>>,
    /// Console text already in the console editor.
    console_shown: usize,
    /// The Console should scroll to its end once laid out (text arrived,
    /// or the tab was shown).
    console_end: bool,
    /// The last session's name, for its tab.
    shown_name: String,
}

impl Debug {
    /// The Debug tool window (bottom, ⌘5).
    pub fn tool_window(&self) -> ToolWindow {
        let (requests, ids, tab) = (self.requests.clone(), self.ids.clone(), self.tab.clone());
        let bar_cell: Rc<RefCell<Option<WidgetId>>> = Rc::default();
        let bar_for_content = bar_cell.clone();
        let tab_for_bar = tab.clone();
        ToolWindow {
            id: "debug".into(),
            title: "Debug".into(),
            anchor: Anchor::Bottom,
            icon: Some(oxide_ui::icons::tool_window_debug().clone()),
            stripe_label: "Db".into(),
            keys: Some("cmd+5".into()),
            open: false,
            title_accessory: Some(Box::new(move |tree: &mut WidgetTree, _| {
                let t = tab_for_bar.clone();
                let bar = tree.add(
                    TabBar::new()
                        .inline()
                        .small()
                        .on_select(move |_, i| *t.borrow_mut() = i),
                );
                if let Some(b) = tree.get_mut_quiet::<TabBar>(bar) {
                    b.set_tabs(
                        vec![
                            TabItem {
                                title: "Debugger".into(),
                                ..Default::default()
                            },
                            TabItem {
                                title: "Console".into(),
                                ..Default::default()
                            },
                        ],
                        Some(0),
                    );
                }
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
                tree.add_child(
                    col,
                    Toolbar {
                        buttons: vec![
                            (
                                oxide_ui::icons::run_resume().clone(),
                                Request::Resume,
                                "Resume Program  ⌥⌘R",
                            ),
                            (
                                oxide_ui::icons::run_pause().clone(),
                                Request::Pause,
                                "Pause Program",
                            ),
                            (
                                oxide_ui::icons::run_stop().clone(),
                                Request::Stop,
                                "Stop  ⌘F2",
                            ),
                            (
                                oxide_ui::icons::run_step_over().clone(),
                                Request::StepOver,
                                "Step Over  F8",
                            ),
                            (
                                oxide_ui::icons::run_step_into().clone(),
                                Request::StepInto,
                                "Step Into  F7",
                            ),
                            (
                                oxide_ui::icons::run_step_out().clone(),
                                Request::StepOut,
                                "Step Out  ⇧F8",
                            ),
                        ],
                        hover: None,
                        left: 0.0,
                        requests: r.clone(),
                    },
                );
                let debugger = tree.add_child(col, Panel::new(fill(1.0, FlexDirection::Row)));
                let left = tree.add_child(debugger, Panel::new(fill(1.0, FlexDirection::Column)));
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
                let right = tree.add_child(debugger, Panel::new(fill(2.0, FlexDirection::Column)));
                let (_, doc) = scroll_view(tree, right, Style::default());
                let vars = tree.add_child(
                    doc,
                    Vars {
                        rows: Vec::new(),
                        selected: None,
                        message: "Variables appear here when the program stops".into(),
                        requests: r,
                    },
                );
                let console_box = tree.add_child(col, Panel::new(fill(1.0, FlexDirection::Column)));
                let mut console = EditorView::new("", None, Box::new(|_| Vec::new())).plain("");
                console.set_minimap(false);
                let console_view = tree.add_child(console_box, console);
                tree.set_hidden(console_box, true);
                let bar = bar_for_content.borrow().unwrap_or(console_box);
                *ids.borrow_mut() = Some(Ids {
                    bar,
                    frames,
                    vars,
                    console: console_view,
                    debugger,
                });
                // The console's box is the console view's parent.
                col
            }),
        }
    }

    // ── Starting ────────────────────────────────────────────────────────

    /// Debug `plan` with `adapter`: build on a worker, then launch.
    pub fn start(&mut self, plan: DebugPlan, adapter: AdapterSpec, waker: &Waker) {
        self.stop();
        let mut s = Session::new(plan.name.clone(), adapter);
        let (tx, rx) = channel();
        let w = waker.clone();
        let build = plan.build.clone();
        let launch = plan.launch;
        s.say(&match &build {
            Some(b) => format!("{} {}", b.program, b.args.join(" ")),
            None => "Starting…".into(),
        });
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
        self.session = Some(s);
    }

    /// Stop the session (the adapter ends the program).
    pub fn stop(&mut self) {
        if let Some(s) = &mut self.session
            && s.phase != Phase::Ended
        {
            s.send(
                "disconnect",
                json!({ "terminateDebuggee": true }),
                Pending::Other,
            );
            s.phase = Phase::Ended;
            s.say("Stopped");
            s.client = None;
            s.build = None;
        }
    }

    pub fn running(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.phase != Phase::Ended)
    }

    pub fn stopped(&self) -> bool {
        self.session
            .as_ref()
            .is_some_and(|s| s.phase == Phase::Stopped)
    }

    /// Resume, pause or step the stopped (or running) program.
    pub fn act(&mut self, req: Request) -> Vec<Effect> {
        let mut out = Vec::new();
        let files = self.breakpoints.files();
        let Some(s) = &mut self.session else {
            return out;
        };
        let t = s.thread_id();
        match req {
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
                s.frames.clear();
                s.vars.clear();
                s.changed = true;
                out.push(Effect::Resumed);
            }
            Request::Pause if s.phase == Phase::Running => {
                s.send("pause", protocol::thread_args(t), Pending::Other);
            }
            Request::Stop => {
                self.stop();
                out.push(Effect::Resumed);
                out.push(Effect::Ended);
            }
            Request::Frame(i) if i < s.frames.len() => {
                s.frame = i;
                s.vars.clear();
                s.changed = true;
                let id = s.frames[i].id;
                s.send("scopes", json!({ "frameId": id }), Pending::Scopes);
                if let Some((p, l)) = s.place() {
                    out.push(Effect::Show(p, l));
                }
            }
            Request::Toggle(i) if i < s.vars.len() => {
                let row = s.vars[i].clone();
                if row.expanded {
                    // Collapse: drop its descendants.
                    let end = (i + 1..s.vars.len())
                        .find(|&j| s.vars[j].depth <= row.depth)
                        .unwrap_or(s.vars.len());
                    s.vars.drain(i + 1..end);
                    s.vars[i].expanded = false;
                    s.changed = true;
                } else if row.var.variables_reference != 0 {
                    s.vars[i].expanded = true;
                    let r = row.var.variables_reference;
                    s.send(
                        "variables",
                        json!({ "variablesReference": r }),
                        Pending::Variables(Some(r)),
                    );
                }
            }
            _ => {}
        }
        let _ = files;
        out
    }

    /// Send `path`'s breakpoints again (one was added, removed or moved).
    pub fn breakpoints_changed(&mut self, path: &Path) {
        let (ids, bps) = self.breakpoints.source(path);
        if let Some(s) = &mut self.session
            && matches!(s.phase, Phase::Running | Phase::Stopped)
        {
            s.send(
                "setBreakpoints",
                protocol::set_breakpoints(path, &bps),
                Pending::SetBreakpoints(ids),
            );
        }
    }

    // ── Each frame ──────────────────────────────────────────────────────

    /// Take the build's and the adapter's news; return what the workbench
    /// should do.
    pub fn poll(&mut self, waker: Option<&Waker>) -> Vec<Effect> {
        let mut out = Vec::new();
        let Some(s) = &mut self.session else {
            return out;
        };
        // The build.
        let msgs: Vec<BuildMsg> = s
            .build
            .as_ref()
            .map(|r| r.try_iter().collect())
            .unwrap_or_default();
        for m in msgs {
            match m {
                BuildMsg::Line(l) => s.say(&l),
                BuildMsg::Done(Err(e)) => {
                    s.say(&e);
                    s.phase = Phase::Ended;
                    s.build = None;
                    out.push(Effect::Notice(e));
                    out.push(Effect::Ended);
                }
                BuildMsg::Done(Ok(mut launch)) => {
                    s.build = None;
                    // The language's part under the profile's.
                    let mut merged = s.adapter.launch.clone();
                    crate::language::merge(&mut merged, &launch);
                    launch = merged;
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
                    match DapClient::spawn(&path, &[], move || w.wake()) {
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
        // The adapter.
        let events = s.client.as_ref().map(|c| c.poll()).unwrap_or_default();
        let files = self.breakpoints.files();
        let sources: Vec<(PathBuf, Vec<u64>, Vec<SourceBreakpoint>)> = files
            .into_iter()
            .map(|p| {
                let (ids, bps) = self.breakpoints.source(&p);
                (p, ids, bps)
            })
            .collect();
        let Some(s) = &mut self.session else {
            return out;
        };
        let mut verified: Vec<(u64, bool)> = Vec::new();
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
                    if !success {
                        if !matches!(what, Pending::Other) {
                            s.say(&format!(
                                "{command} failed: {}",
                                message.clone().unwrap_or_default()
                            ));
                        }
                        if matches!(what, Pending::Launch) {
                            s.phase = Phase::Ended;
                            out.push(Effect::Notice(format!(
                                "The debugger couldn't launch it: {}",
                                message.unwrap_or_default()
                            )));
                            out.push(Effect::Ended);
                        }
                        continue;
                    }
                    match what {
                        Pending::Initialize => {
                            let args = s.launch_args.take().unwrap_or(json!({}));
                            s.send("launch", args, Pending::Launch);
                        }
                        Pending::SetBreakpoints(ids) => {
                            for (id, b) in ids.iter().zip(protocol::breakpoints(&body)) {
                                verified.push((*id, b.verified));
                            }
                        }
                        Pending::Threads => {
                            if s.thread.is_none() {
                                s.thread = protocol::threads(&body).first().map(|t| t.id);
                            }
                            if let Some(t) = s.thread {
                                s.send("stackTrace", protocol::stack_trace(t), Pending::StackTrace);
                            }
                        }
                        Pending::StackTrace => {
                            s.frames = protocol::stack_frames(&body);
                            // The first frame with source (not a library's).
                            s.frame = s.frames.iter().position(|f| f.path.is_some()).unwrap_or(0);
                            s.changed = true;
                            if let Some(f) = s.frames.get(s.frame) {
                                let id = f.id;
                                s.send("scopes", json!({ "frameId": id }), Pending::Scopes);
                            }
                            if let Some((p, l)) = s.place() {
                                out.push(Effect::Show(p, l));
                            }
                        }
                        Pending::Scopes => {
                            let scopes = protocol::scopes(&body);
                            // Locals at the top level; other scopes as rows to
                            // open.
                            let locals = scopes
                                .iter()
                                .position(|sc| sc.name.to_lowercase().contains("local"))
                                .unwrap_or(0);
                            s.vars = scopes
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| *i != locals)
                                .map(|(_, sc)| VarRow {
                                    depth: 0,
                                    var: Variable {
                                        name: sc.name.clone(),
                                        value: String::new(),
                                        ty: None,
                                        variables_reference: sc.variables_reference,
                                    },
                                    expanded: false,
                                })
                                .collect();
                            s.changed = true;
                            if let Some(sc) = scopes.get(locals) {
                                s.send(
                                    "variables",
                                    json!({ "variablesReference": sc.variables_reference }),
                                    Pending::Variables(None),
                                );
                            }
                        }
                        Pending::Variables(parent) => {
                            let vars = protocol::variables(&body);
                            match parent {
                                None => {
                                    let rows: Vec<VarRow> = vars
                                        .into_iter()
                                        .map(|v| VarRow {
                                            depth: 0,
                                            var: v,
                                            expanded: false,
                                        })
                                        .collect();
                                    s.vars.splice(0..0, rows);
                                }
                                Some(r) => {
                                    if let Some(i) = s.vars.iter().position(|row| {
                                        row.var.variables_reference == r && row.expanded
                                    }) {
                                        let depth = s.vars[i].depth + 1;
                                        let rows: Vec<VarRow> = vars
                                            .into_iter()
                                            .map(|v| VarRow {
                                                depth,
                                                var: v,
                                                expanded: false,
                                            })
                                            .collect();
                                        s.vars.splice(i + 1..i + 1, rows);
                                    }
                                }
                            }
                            s.changed = true;
                        }
                        Pending::Launch | Pending::ConfigurationDone | Pending::Other => {}
                    }
                }
                DapEvent::Event { event, body } => match event.as_str() {
                    "initialized" => {
                        for (p, ids, bps) in &sources {
                            s.send(
                                "setBreakpoints",
                                protocol::set_breakpoints(p, bps),
                                Pending::SetBreakpoints(ids.clone()),
                            );
                        }
                        s.send("configurationDone", json!({}), Pending::ConfigurationDone);
                        s.phase = Phase::Running;
                    }
                    "stopped" => {
                        let st = protocol::stopped(&body);
                        s.phase = Phase::Stopped;
                        s.thread = st.thread.or(s.thread);
                        s.frames.clear();
                        s.vars.clear();
                        s.changed = true;
                        if let Some(t) = s.thread {
                            s.send("stackTrace", protocol::stack_trace(t), Pending::StackTrace);
                        } else {
                            s.send("threads", json!({}), Pending::Threads);
                        }
                    }
                    "continued" => {
                        s.phase = Phase::Running;
                        s.frames.clear();
                        s.vars.clear();
                        s.changed = true;
                        out.push(Effect::Resumed);
                    }
                    "output" => {
                        let (category, text) = protocol::output(&body);
                        if category != "telemetry" {
                            s.console.push_str(&text);
                            s.changed = true;
                        }
                    }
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
                        s.client = None;
                        s.frames.clear();
                        s.vars.clear();
                        s.changed = true;
                        out.push(Effect::Resumed);
                        out.push(Effect::Ended);
                    }
                    _ => {}
                },
                DapEvent::Request { seq, command, .. } => {
                    // Nothing asked for is supported (e.g. runInTerminal).
                    if let Some(c) = &mut s.client {
                        c.respond(seq, &command, false, Value::Null);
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
        for (id, v) in verified {
            if let Some(b) = self.breakpoints.list.iter_mut().find(|b| b.id == id) {
                b.verified = Some(v);
            }
        }
        out
    }

    /// Bring the Debug window's widgets up to date.
    pub fn sync_ui(&mut self, tree: &mut WidgetTree) {
        let Some(ids) = *self.ids.borrow() else {
            return;
        };
        // The tab: the debugger or the Console.
        let console_tab = *self.tab.borrow() == 1;
        let console_box = tree.parent(ids.console);
        if tree.is_hidden(ids.debugger) != console_tab {
            tree.set_hidden(ids.debugger, console_tab);
            if let Some(c) = console_box {
                tree.set_hidden(c, !console_tab);
            }
            tree.set_needs_layout();
            self.console_end = console_tab;
        }
        // Follow the output, after the layout that sized the view.
        let h = tree.frame(ids.console).h;
        if self.console_end && console_tab && h > 0.0 {
            self.console_end = false;
            if let Some(e) = tree.get_mut::<EditorView>(ids.console) {
                // The last line at the bottom (not scrolled past the end).
                let all = e.buffer.line_count() as f32 * e.line_height();
                e.set_scroll_y(all - h);
            }
        }
        if let Some(b) = tree.get_mut_quiet::<TabBar>(ids.bar)
            && b.selected() != Some(console_tab as usize)
        {
            let rects = b.set_selected(Some(console_tab as usize));
            for r in rects {
                tree.invalidate(r);
            }
        }
        let Some(s) = &mut self.session else { return };
        if s.name != self.shown_name {
            self.shown_name = s.name.clone();
            self.console_shown = 0;
            if let Some(e) = tree.get_mut::<EditorView>(ids.console) {
                let len = e.buffer.len_chars();
                e.apply_edits_keeping_caret(vec![(0..len, String::new())]);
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
        if let Some(v) = tree.get_mut::<Vars>(ids.vars) {
            v.rows = s.vars.clone();
            v.message = message.into();
            v.selected = v.selected.filter(|&i| i < v.rows.len());
        }
        tree.set_needs_layout();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_show_the_function_its_line_and_file() {
        let f = |name: &str, path: Option<&str>| StackFrame {
            id: 1,
            name: name.into(),
            path: path.map(PathBuf::from),
            line: 45,
            column: 1,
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
        let (ids, bps) = b.source(p);
        assert_eq!(ids, [marks[0].id]);
        assert_eq!(bps[0].line, 12, "1-based on the wire");
        b.list[0].condition = Some("x > 3".into());
        assert_eq!(b.marks(p)[0].kind, BreakpointKind::Conditional);
        b.list[0].enabled = false;
        assert!(b.source(p).1.is_empty(), "disabled ones aren't sent");
    }
}
