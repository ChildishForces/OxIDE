//! The debugger's tools for agents (S26, IntelliJ's MCP server's
//! `xdebug_*` tools): breakpoints listed, added and removed; a
//! configuration debugged (asked first, as a run is, unless brave mode);
//! the session's state (threads, the stack, the selected frame's
//! variables); an expression evaluated in a frame; resume, pause, step
//! and stop. Each works through the Debug window's own machinery (the
//! breakpoints the gutter shows, the window's requests), so what an
//! agent does shows there as it happens; calls that wait for the program
//! to stop are [`DebugWait`]s.

use std::path::Path;
use std::time::{Duration, Instant};

use oxide_ui::kit::WidgetTree;
use serde_json::{Value, json};

use crate::Workbench;
use crate::agent_tools::{ToolCall, text};
use crate::debug::{Phase, Request, Session};

fn tool(name: &str, description: &str, props: Value, required: &[&str], read_only: bool) -> Value {
    let mut t = json!({
        "name": name,
        "description": description,
        "inputSchema": { "type": "object", "properties": props, "required": required },
    });
    if read_only {
        t["annotations"] = json!({ "readOnlyHint": true });
    }
    t
}

/// The tools' descriptions, for `tools/list`.
pub fn tools() -> Vec<Value> {
    let file = || json!({ "type": "string", "description": "The file: absolute, or relative to the project." });
    let line = || json!({ "type": "integer", "description": "1-based line." });
    let timeout = || json!({ "type": "integer", "description": "Milliseconds to wait at most for the program to stop (default 30000)." });
    vec![
        tool(
            "xdebug_list_breakpoints",
            "The project's breakpoints: each one's file, line, condition, log message and whether it's enabled.",
            json!({}),
            &[],
            true,
        ),
        tool(
            "xdebug_add_breakpoint",
            "Add a line breakpoint (shown in the editor's gutter), with an optional condition (an expression in the program's language) or a log message (the program then doesn't stop).",
            json!({
                "filePath": file(), "line": line(),
                "condition": { "type": "string", "description": "Stop only when this is true (optional)." },
                "logMessage": { "type": "string", "description": "Log this instead of stopping; {expressions} in braces are evaluated (optional)." },
            }),
            &["filePath", "line"],
            false,
        ),
        tool(
            "xdebug_remove_breakpoint",
            "Remove the breakpoint on a line.",
            json!({ "filePath": file(), "line": line() }),
            &["filePath", "line"],
            false,
        ),
        tool(
            "xdebug_start_debug_session",
            "Debug a run configuration (as get_run_configurations names it) and wait until the program stops at a breakpoint, ends, or the time's up; answers with the session's state. The user may be asked first.",
            json!({ "configurationName": { "type": "string", "description": "The run configuration's name, as get_run_configurations lists it." }, "timeout": timeout() }),
            &["configurationName"],
            false,
        ),
        tool(
            "xdebug_get_state",
            "The debug session's state: whether it's running or stopped (and why), the stopped thread's stack (frame numbers, functions, files and lines) and the selected frame's variables. With frameIndex, that frame is selected first.",
            json!({ "frameIndex": { "type": "integer", "description": "A frame of the stack, 0 the innermost (optional)." } }),
            &[],
            true,
        ),
        tool(
            "xdebug_evaluate",
            "Evaluate an expression in the stopped program's selected frame (or frameIndex's), as Evaluate Expression does, and answer with its value and fields.",
            json!({
                "expression": { "type": "string", "description": "The expression, in the debugged program's language." },
                "frameIndex": { "type": "integer", "description": "A frame of the stack, 0 the innermost (optional)." },
            }),
            &["expression"],
            false,
        ),
        tool(
            "xdebug_control",
            "Resume, pause, step over, step into, step out of the current line or function, or stop the debug session; waits until the program stops again (or ends, or the time's up) and answers with the state.",
            json!({
                "action": { "type": "string", "enum": ["resume", "pause", "step_over", "step_into", "step_out", "stop"], "description": "What to do: resume until the next breakpoint, pause, step over the line, into the call on it, out of the function, or stop the session." },
                "timeout": timeout(),
            }),
            &["action"],
            false,
        ),
    ]
}

/// What a debugger call waits for.
pub(crate) enum DebugWait {
    /// A session for the configuration to stop or end.
    Started {
        call: ToolCall,
        name: String,
        since: Instant,
        limit: Duration,
    },
    /// The program to run and stop again (or end).
    Control {
        call: ToolCall,
        ran: bool,
        since: Instant,
        limit: Duration,
    },
    /// Evaluate's answer.
    Eval {
        call: ToolCall,
        before: u64,
        since: Instant,
    },
    /// A frame's variables after it's selected.
    Frame { call: ToolCall, since: Instant },
}

fn phase_text(p: &Phase) -> &'static str {
    match p {
        Phase::Building => "building",
        Phase::Starting => "starting",
        Phase::Running => "running",
        Phase::Stopped => "stopped",
        Phase::Ended => "ended",
    }
}

/// A session's state as text.
pub fn state_text(s: &Session, root: &Path) -> String {
    let mut out = format!(
        "Session \u{2018}{}\u{2019}: {}",
        s.name,
        phase_text(&s.phase)
    );
    if s.phase == Phase::Stopped && !s.stop_reason.is_empty() {
        out.push_str(&format!(" ({})", s.stop_reason));
    }
    out.push('\n');
    if s.phase == Phase::Ended {
        let tail: Vec<&str> = s.console.lines().rev().take(20).collect();
        if !tail.is_empty() {
            out.push_str("Console (last lines):\n");
            for l in tail.into_iter().rev() {
                out.push_str(&format!("  {l}\n"));
            }
        }
        return out;
    }
    if s.phase != Phase::Stopped {
        return out;
    }
    if let Some(t) = s.thread {
        let name = s
            .threads
            .iter()
            .find(|x| x.id == t)
            .map_or_else(String::new, |x| format!(" {}", x.name));
        out.push_str(&format!("Thread {t}{name}\n"));
    }
    out.push_str("Stack:\n");
    for (i, f) in s.frames.iter().enumerate().take(40) {
        let mark = if i == s.frame { ">" } else { " " };
        let place = match &f.path {
            Some(p) => {
                let p = p.strip_prefix(root).unwrap_or(p);
                format!("{}:{}", p.display(), f.line)
            }
            None => "(no source)".into(),
        };
        out.push_str(&format!("{mark} #{i} {} at {place}\n", f.name));
    }
    if s.frames.len() > 40 {
        out.push_str(&format!("  … {} more frames\n", s.frames.len() - 40));
    }
    out.push_str(&format!("Variables (frame #{}):\n", s.frame));
    let rows: Vec<_> = s.vars.iter().skip(s.watch_count).collect();
    if rows.is_empty() {
        out.push_str("  (none)\n");
    }
    for r in rows.iter().take(200) {
        let ty = r
            .var
            .ty
            .as_deref()
            .map_or_else(String::new, |t| format!(": {t}"));
        out.push_str(&format!(
            "{}{}{ty} = {}\n",
            "  ".repeat(r.depth + 1),
            r.var.name,
            r.var.value
        ));
    }
    out
}

/// The 0-based line from a 1-based argument.
fn line0(a: &Value) -> Option<usize> {
    a["line"]
        .as_u64()
        .filter(|l| *l >= 1)
        .map(|l| l as usize - 1)
}

impl Workbench {
    fn debug_fail(&self, call: &ToolCall, why: impl Into<String>) {
        self.answer_tool(call, text(why.into(), true));
    }

    fn debug_state(&self) -> Option<String> {
        self.debug.session().map(|s| state_text(s, &self.root_dir))
    }

    /// One of the debugger's tools.
    pub(crate) fn debug_tool(&mut self, tree: &mut WidgetTree, call: ToolCall) {
        let a = call.arguments.clone();
        let now = Instant::now();
        let limit = Duration::from_millis(
            a["timeout"]
                .as_u64()
                .unwrap_or(30_000)
                .clamp(1_000, 3_600_000),
        );
        match call.name.as_str() {
            "xdebug_list_breakpoints" => {
                let mut out = String::new();
                for b in &self.debug.breakpoints.list {
                    if b.temporary {
                        continue;
                    }
                    let p = b.path.strip_prefix(&self.root_dir).unwrap_or(&b.path);
                    out.push_str(&format!("{}:{}", p.display(), b.line + 1));
                    if !b.enabled {
                        out.push_str(" (disabled)");
                    }
                    if let Some(c) = &b.condition {
                        out.push_str(&format!(" if {c}"));
                    }
                    if let Some(l) = &b.log {
                        out.push_str(&format!(" logs \u{2018}{l}\u{2019}"));
                    }
                    out.push('\n');
                }
                if out.is_empty() {
                    out = "No breakpoints.".into();
                }
                self.answer_tool(&call, text(out, false));
            }
            "xdebug_add_breakpoint" | "xdebug_remove_breakpoint" => {
                let path = match self.tool_read_path(a["filePath"].as_str().unwrap_or("")) {
                    Ok(p) => p,
                    Err(e) => return self.debug_fail(&call, e),
                };
                let Some(line) = line0(&a) else {
                    return self.debug_fail(&call, "Say which line (`line`, 1-based).");
                };
                if !path.is_file() {
                    return self.debug_fail(&call, format!("{}: no such file.", path.display()));
                }
                if call.name == "xdebug_remove_breakpoint" {
                    if self.debug.breakpoints.at(&path, line).is_none() {
                        return self.debug_fail(
                            &call,
                            format!("There's no breakpoint on line {}.", line + 1),
                        );
                    }
                    self.debug.breakpoints.toggle(&path, line);
                } else {
                    if !self.debuggable(&path) {
                        return self.debug_fail(&call, "No debugger handles this file's language.");
                    }
                    let id = match self.debug.breakpoints.at(&path, line) {
                        Some(b) => b.id,
                        None => self.debug.breakpoints.add(&path, line, false),
                    };
                    if let Some(b) = self.debug.breakpoints.get_mut(id) {
                        let s = |k: &str| {
                            a[k].as_str()
                                .map(str::trim)
                                .filter(|v| !v.is_empty())
                                .map(str::to_string)
                        };
                        b.condition = s("condition");
                        b.log = s("logMessage");
                        b.suspend = b.log.is_none();
                        b.enabled = true;
                    }
                }
                self.debug.breakpoints_changed(&path);
                for f in std::mem::take(&mut self.debug.breakpoints.waiting_freed) {
                    self.debug.breakpoints_changed(&f);
                }
                let what = if call.name == "xdebug_remove_breakpoint" {
                    "Removed"
                } else {
                    "Added"
                };
                self.answer_tool(
                    &call,
                    text(
                        format!("{what} the breakpoint on line {}.", line + 1),
                        false,
                    ),
                );
            }
            "xdebug_start_debug_session" => {
                if a["configurationName"]
                    .as_str()
                    .unwrap_or("")
                    .trim()
                    .is_empty()
                {
                    return self
                        .debug_fail(&call, "Say which configuration (`configurationName`).");
                }
                if self.settings.bool(crate::ide_tools::BRAVE_KEY) {
                    self.debug_confirmed(tree, call);
                } else {
                    self.ask_to_run(tree, call);
                }
            }
            "xdebug_get_state" => {
                let Some(s) = self.debug.session() else {
                    return self.debug_fail(
                        &call,
                        "No debug session (start one with xdebug_start_debug_session).",
                    );
                };
                if let Some(i) = a["frameIndex"].as_u64() {
                    let i = i as usize;
                    if s.phase != Phase::Stopped || i >= s.frames.len() {
                        return self
                            .debug_fail(&call, "No such frame: the program isn't stopped there.");
                    }
                    if i != s.frame {
                        self.debug.push_request(Request::Frame(i));
                        self.tool_waits.push(crate::ide_tools::Wait::Debug(Box::new(
                            DebugWait::Frame { call, since: now },
                        )));
                        return;
                    }
                }
                let t = self.debug_state().unwrap_or_default();
                self.answer_tool(&call, text(t, false));
            }
            "xdebug_evaluate" => {
                let expr = a["expression"].as_str().unwrap_or("").trim().to_string();
                if expr.is_empty() {
                    return self.debug_fail(&call, "Say what to evaluate (`expression`).");
                }
                let Some(s) = self.debug.session() else {
                    return self.debug_fail(&call, "No debug session.");
                };
                if s.phase != Phase::Stopped {
                    return self.debug_fail(
                        &call,
                        "The program isn't stopped: pause it or wait for a breakpoint.",
                    );
                }
                if let Some(i) = a["frameIndex"].as_u64() {
                    if i as usize >= s.frames.len() {
                        return self.debug_fail(&call, "No such frame.");
                    }
                    if i as usize != s.frame {
                        self.debug.push_request(Request::Frame(i as usize));
                    }
                }
                let before = self.debug.eval_count();
                self.debug.push_request(Request::Evaluate(expr));
                self.tool_waits
                    .push(crate::ide_tools::Wait::Debug(Box::new(DebugWait::Eval {
                        call,
                        before,
                        since: now,
                    })));
            }
            "xdebug_control" => {
                let Some(s) = self.debug.session() else {
                    return self.debug_fail(&call, "No debug session.");
                };
                let req = match a["action"].as_str().unwrap_or("") {
                    "resume" => Request::Resume,
                    "pause" => Request::Pause,
                    "step_over" => Request::StepOver,
                    "step_into" => Request::StepInto,
                    "step_out" => Request::StepOut,
                    "stop" => Request::Stop,
                    other => {
                        return self.debug_fail(&call, format!("Unknown action \u{2018}{other}\u{2019}: resume, pause, step_over, step_into, step_out or stop."));
                    }
                };
                let stepping = matches!(
                    req,
                    Request::Resume | Request::StepOver | Request::StepInto | Request::StepOut
                );
                if stepping && s.phase != Phase::Stopped {
                    return self.debug_fail(&call, "The program isn't stopped.");
                }
                let pausing = matches!(req, Request::Pause);
                self.debug.push_request(req);
                self.tool_waits.push(crate::ide_tools::Wait::Debug(Box::new(
                    DebugWait::Control {
                        call,
                        ran: pausing,
                        since: now,
                        limit,
                    },
                )));
            }
            _ => self.debug_fail(&call, format!("Unknown tool {}", call.name)),
        }
    }

    /// Debug the configuration (confirmed, or brave).
    pub(crate) fn debug_confirmed(&mut self, tree: &mut WidgetTree, call: ToolCall) {
        let name = call.arguments["configurationName"]
            .as_str()
            .unwrap_or("")
            .to_string();
        if self.run_configs.get(&name).is_none() {
            let names: Vec<String> = self
                .run_configs
                .list
                .iter()
                .map(|c| c.name.clone())
                .collect();
            return self.debug_fail(
                &call,
                format!(
                    "No configuration \u{2018}{name}\u{2019}. There are: {}.",
                    names.join(", ")
                ),
            );
        }
        let limit = Duration::from_millis(
            call.arguments["timeout"]
                .as_u64()
                .unwrap_or(60_000)
                .clamp(1_000, 3_600_000),
        );
        self.debug_configuration(tree, &name);
        self.tool_waits.push(crate::ide_tools::Wait::Debug(Box::new(
            DebugWait::Started {
                call,
                name,
                since: Instant::now(),
                limit,
            },
        )));
    }

    /// A debugger wait moved on: `None` once answered.
    pub(crate) fn step_debug_wait(&mut self, w: DebugWait) -> Option<DebugWait> {
        match w {
            DebugWait::Started {
                call,
                name,
                since,
                limit,
            } => {
                let s = self.debug.sessions.iter().find(|s| s.name == name);
                match s.map(|s| (&s.phase, state_text(s, &self.root_dir))) {
                    Some((Phase::Stopped | Phase::Ended, t)) => {
                        self.answer_tool(&call, text(t, false));
                        None
                    }
                    other if since.elapsed() >= limit => {
                        let t = other.map_or_else(
                            || format!("The session for \u{2018}{name}\u{2019} didn't start in time."),
                            |(_, t)| format!("{t}(It hasn't stopped yet: it runs on. Call xdebug_get_state later, or xdebug_control with pause.)"),
                        );
                        self.answer_tool(&call, text(t, false));
                        None
                    }
                    _ => Some(DebugWait::Started {
                        call,
                        name,
                        since,
                        limit,
                    }),
                }
            }
            DebugWait::Control {
                call,
                mut ran,
                since,
                limit,
            } => {
                let Some(s) = self.debug.session() else {
                    self.answer_tool(&call, text("The session ended.".to_string(), false));
                    return None;
                };
                ran |= s.phase != Phase::Stopped;
                let settled = matches!(s.phase, Phase::Ended)
                    || (ran && s.phase == Phase::Stopped && !s.frames.is_empty());
                if settled || since.elapsed() >= limit {
                    let mut t = state_text(s, &self.root_dir);
                    if !settled {
                        t.push_str("(It hasn't stopped yet.)\n");
                    }
                    self.answer_tool(&call, text(t, false));
                    return None;
                }
                Some(DebugWait::Control {
                    call,
                    ran,
                    since,
                    limit,
                })
            }
            DebugWait::Eval {
                call,
                before,
                since,
            } => {
                let done = self.debug.eval_count() != before;
                let late = since.elapsed() >= Duration::from_secs(15);
                if !done && !late {
                    return Some(DebugWait::Eval {
                        call,
                        before,
                        since,
                    });
                }
                let Some(s) = self.debug.session() else {
                    self.answer_tool(&call, text("The session ended.".to_string(), true));
                    return None;
                };
                if !done || s.eval.is_empty() {
                    self.answer_tool(
                        &call,
                        text("No answer from the debugger.".to_string(), true),
                    );
                    return None;
                }
                let mut out = String::new();
                for r in s.eval.iter().take(200) {
                    let ty = r
                        .var
                        .ty
                        .as_deref()
                        .map_or_else(String::new, |t| format!(": {t}"));
                    out.push_str(&format!(
                        "{}{}{ty} = {}\n",
                        "  ".repeat(r.depth),
                        r.var.name,
                        r.var.value
                    ));
                }
                self.answer_tool(&call, text(out, false));
                None
            }
            DebugWait::Frame { call, since } => {
                if since.elapsed() < Duration::from_millis(600) {
                    return Some(DebugWait::Frame { call, since });
                }
                let t = self
                    .debug_state()
                    .unwrap_or_else(|| "No debug session.".into());
                self.answer_tool(&call, text(t, false));
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_described() {
        let t = tools();
        let names: Vec<&str> = t.iter().map(|t| t["name"].as_str().unwrap()).collect();
        assert_eq!(
            names,
            [
                "xdebug_list_breakpoints",
                "xdebug_add_breakpoint",
                "xdebug_remove_breakpoint",
                "xdebug_start_debug_session",
                "xdebug_get_state",
                "xdebug_evaluate",
                "xdebug_control"
            ]
        );
        assert_eq!(t[0]["annotations"]["readOnlyHint"], true);
    }
}
