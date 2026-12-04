//! The part of the Debug Adapter Protocol the IDE uses: request arguments
//! and the replies and events read back. Lines and columns are 1-based on
//! the wire (we say so in `initialize`); the IDE's are 0-based, and
//! conversion happens at its edge, not here.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// `initialize`'s arguments for adapter `adapter_id`.
pub fn initialize(adapter_id: &str) -> Value {
    json!({
        "clientID": "oxide",
        "clientName": "OxIDE",
        "adapterID": adapter_id,
        "linesStartAt1": true,
        "columnsStartAt1": true,
        "pathFormat": "path",
        "supportsVariableType": true,
        "supportsVariablePaging": false,
        "supportsRunInTerminalRequest": false,
        // A session per process the adapter debugs (js-debug, D-526).
        "supportsStartDebuggingRequest": true,
        // The debugger console draws ANSI colours (S25: `console.log`'s
        // `%c` styles, as js-debug writes them).
        "supportsANSIStyling": true,
        "locale": "en",
    })
}

/// A line breakpoint as the IDE asks for it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SourceBreakpoint {
    /// 1-based.
    pub line: u32,
    /// Stop only when this expression is true.
    pub condition: Option<String>,
    /// Stop only on hits matching this (`3`, `>= 5`…, the adapter's syntax).
    pub hit_condition: Option<String>,
    /// Log this instead of stopping (a logpoint; `{expr}` interpolates).
    pub log_message: Option<String>,
}

/// `setBreakpoints`' arguments: every breakpoint in `path` (replacing the
/// file's previous set).
pub fn set_breakpoints(path: &Path, breakpoints: &[SourceBreakpoint]) -> Value {
    let bps: Vec<Value> = breakpoints
        .iter()
        .map(|b| {
            let mut v = json!({ "line": b.line });
            if let Some(c) = &b.condition {
                v["condition"] = json!(c);
            }
            if let Some(h) = &b.hit_condition {
                v["hitCondition"] = json!(h);
            }
            if let Some(l) = &b.log_message {
                v["logMessage"] = json!(l);
            }
            v
        })
        .collect();
    json!({
        "source": { "path": path.to_string_lossy() },
        "breakpoints": bps,
        "sourceModified": false,
    })
}

/// A breakpoint as the adapter set it.
#[derive(Clone, Debug, PartialEq)]
pub struct Breakpoint {
    pub id: Option<i64>,
    /// It resolved to code (else it shows hollow).
    pub verified: bool,
    /// Where it ended up (1-based), if the adapter moved it.
    pub line: Option<u32>,
    pub message: Option<String>,
}

pub fn breakpoints(body: &Value) -> Vec<Breakpoint> {
    body["breakpoints"]
        .as_array()
        .map(|a| a.iter().map(breakpoint).collect())
        .unwrap_or_default()
}

pub fn breakpoint(b: &Value) -> Breakpoint {
    Breakpoint {
        id: b["id"].as_i64(),
        verified: b["verified"].as_bool().unwrap_or(false),
        line: b["line"].as_u64().map(|l| l as u32),
        message: b["message"].as_str().map(str::to_string),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    pub id: i64,
    pub name: String,
}

pub fn threads(body: &Value) -> Vec<Thread> {
    body["threads"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|t| Thread {
                    id: t["id"].as_i64().unwrap_or(0),
                    name: t["name"].as_str().unwrap_or("").to_string(),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `stackTrace`'s arguments.
pub fn stack_trace(thread: i64) -> Value {
    json!({ "threadId": thread, "startFrame": 0, "levels": 200 })
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StackFrame {
    pub id: i64,
    pub name: String,
    /// The source file, if the frame has one.
    pub path: Option<PathBuf>,
    /// 1-based (0 when there's no source).
    pub line: u32,
    pub column: u32,
    /// Where its code is (`instructionPointerReference`), for disassembly.
    pub instruction_pointer: Option<String>,
}

pub fn stack_frames(body: &Value) -> Vec<StackFrame> {
    body["stackFrames"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|f| StackFrame {
                    id: f["id"].as_i64().unwrap_or(0),
                    name: f["name"].as_str().unwrap_or("").to_string(),
                    path: f["source"]["path"].as_str().map(PathBuf::from),
                    line: f["line"].as_u64().unwrap_or(0) as u32,
                    column: f["column"].as_u64().unwrap_or(0) as u32,
                    instruction_pointer: f["instructionPointerReference"]
                        .as_str()
                        .map(str::to_string),
                })
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Scope {
    pub name: String,
    pub variables_reference: i64,
    /// Costly to fetch (globals, registers): not expanded by default.
    pub expensive: bool,
}

pub fn scopes(body: &Value) -> Vec<Scope> {
    body["scopes"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|s| Scope {
                    name: s["name"].as_str().unwrap_or("").to_string(),
                    variables_reference: s["variablesReference"].as_i64().unwrap_or(0),
                    expensive: s["expensive"].as_bool().unwrap_or(false),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// A variable (or a field, an element): expandable when its reference is
/// non-zero.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Variable {
    pub name: String,
    pub value: String,
    pub ty: Option<String>,
    pub variables_reference: i64,
    /// An expression for it in the frame (`evaluateName`): what Add to
    /// Watches and Evaluate use.
    pub evaluate_name: Option<String>,
    /// Where it's declared, and where its value (a function's code, a
    /// pointer's target) is: references for `locations` (0: none).
    pub declaration_location: i64,
    pub value_location: i64,
    /// Its memory (`memoryReference`), for the Memory View.
    pub memory_reference: Option<String>,
}

/// One of `variables`' or `evaluate`'s answers' variables (or results).
fn variable(v: &Value, value_key: &str) -> Variable {
    Variable {
        name: v["name"].as_str().unwrap_or("").to_string(),
        value: v[value_key].as_str().unwrap_or("").to_string(),
        ty: v["type"].as_str().map(str::to_string),
        variables_reference: v["variablesReference"].as_i64().unwrap_or(0),
        evaluate_name: v["evaluateName"].as_str().map(str::to_string),
        declaration_location: v["declarationLocationReference"].as_i64().unwrap_or(0),
        value_location: v["valueLocationReference"].as_i64().unwrap_or(0),
        memory_reference: v["memoryReference"].as_str().map(str::to_string),
    }
}

pub fn variables(body: &Value) -> Vec<Variable> {
    body["variables"]
        .as_array()
        .map(|a| a.iter().map(|v| variable(v, "value")).collect())
        .unwrap_or_default()
}

/// Where an `evaluate` comes from (adapters word results differently).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EvalContext {
    Watch,
    Hover,
    Repl,
}

pub fn evaluate(expression: &str, frame: Option<i64>, context: EvalContext) -> Value {
    let mut v = json!({
        "expression": expression,
        "context": match context {
            EvalContext::Watch => "watch",
            EvalContext::Hover => "hover",
            EvalContext::Repl => "repl",
        },
    });
    if let Some(f) = frame {
        v["frameId"] = json!(f);
    }
    v
}

/// `evaluate`'s answer: the value, its type, and a reference to expand it.
pub fn evaluated(body: &Value) -> Variable {
    Variable {
        name: String::new(),
        ..variable(body, "result")
    }
}

/// A `stopped` event.
#[derive(Clone, Debug, PartialEq)]
pub struct Stopped {
    /// `breakpoint`, `step`, `pause`, `exception`, `entry`…
    pub reason: String,
    pub thread: Option<i64>,
    pub all_threads: bool,
    pub description: Option<String>,
    /// The breakpoints hit (their ids).
    pub hit: Vec<i64>,
}

pub fn stopped(body: &Value) -> Stopped {
    Stopped {
        reason: body["reason"].as_str().unwrap_or("").to_string(),
        thread: body["threadId"].as_i64(),
        all_threads: body["allThreadsStopped"].as_bool().unwrap_or(false),
        description: body["description"]
            .as_str()
            .or(body["text"].as_str())
            .map(str::to_string),
        hit: body["hitBreakpointIds"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default(),
    }
}

/// An `output` event: its category (`stdout`, `stderr`, `console`…) and
/// text.
pub fn output(body: &Value) -> (String, String) {
    (
        body["category"].as_str().unwrap_or("console").to_string(),
        body["output"].as_str().unwrap_or("").to_string(),
    )
}

/// `continue`, `next`, `stepIn`, `stepOut`, `pause`: they take the thread.
pub fn thread_args(thread: i64) -> Value {
    json!({ "threadId": thread })
}

/// Why a request failed (D-416): DAP's structured error when the adapter
/// gives one (`body.error.format`, its `{variables}` filled in: Delve's
/// "Go version go1.23.5 is too old for this version of Delve…"), else the
/// response's short `message`.
pub fn error_text(message: Option<&str>, body: &Value) -> String {
    let e = &body["error"];
    let Some(format) = e["format"].as_str() else {
        return message.unwrap_or_default().to_string();
    };
    let mut text = format.to_string();
    if let Some(vars) = e["variables"].as_object() {
        for (k, v) in vars {
            let v = v.as_str().map_or_else(|| v.to_string(), str::to_string);
            text = text.replace(&format!("{{{k}}}"), &v);
        }
    }
    text
}

/// One of `disassemble`'s instructions (DAP's `DisassembledInstruction`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Instruction {
    /// Its address (`0x…` as the adapter wrote it), as a number.
    pub address: u64,
    pub text: String,
    /// The function it's in (`resolveSymbols`), if the adapter said.
    pub symbol: Option<String>,
    /// Its bytes, as hex.
    pub bytes: Option<String>,
}

/// A `0x…` (or decimal) address as a number.
pub fn address(text: &str) -> Option<u64> {
    let t = text.trim();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => t.parse().ok(),
    }
}

pub fn instructions(body: &Value) -> Vec<Instruction> {
    body["instructions"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|i| {
            Some(Instruction {
                address: address(i["address"].as_str()?)?,
                text: i["instruction"].as_str().unwrap_or("").to_string(),
                symbol: i["symbol"].as_str().map(str::to_string),
                bytes: i["instructionBytes"].as_str().map(str::to_string),
            })
        })
        .collect()
}

/// A `readMemory` answer (S14): where its bytes start, and each byte, or
/// `None` where it couldn't be read (`unreadableBytes` after the data).
pub fn memory(body: &Value) -> Option<(u64, Vec<Option<u8>>)> {
    use base64::Engine;
    let start = address(body["address"].as_str()?)?;
    let data = body["data"]
        .as_str()
        .and_then(|d| base64::engine::general_purpose::STANDARD.decode(d).ok())
        .unwrap_or_default();
    let unreadable = body["unreadableBytes"].as_u64().unwrap_or(0).min(1 << 20) as usize;
    let mut bytes: Vec<Option<u8>> = data.into_iter().map(Some).collect();
    bytes.extend(std::iter::repeat_n(None, unreadable));
    Some((start, bytes))
}

/// The first `0x…` address in a value as debuggers print it (a pointer,
/// `&T 0x16fdfd4c8`, `(int *) 0x…`).
pub fn address_in(text: &str) -> Option<u64> {
    let at = text.find("0x").or_else(|| text.find("0X"))?;
    let hex: String = text[at + 2..]
        .chars()
        .take_while(char::is_ascii_hexdigit)
        .collect();
    u64::from_str_radix(&hex, 16).ok()
}
