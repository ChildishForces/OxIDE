//! A client for the Agent Client Protocol (ACP, ADR 0014): an editor's
//! side of a conversation with a coding agent run as a child process.
//!
//! - **Transport:** JSON-RPC 2.0 over the agent's stdin and stdout, one
//!   message a line. A writer thread owns stdin (callers never block on
//!   the pipe); a reader thread decodes messages into [`AcpEvent`]s,
//!   queued for the UI thread with a wake-up. The agent's standard error is
//!   kept (its last lines) to explain a failed start.
//! - **Requests** (`initialize`, `session/new`, `session/load`,
//!   `session/prompt`, `session/set_mode`, `session/set_config_option`)
//!   return their id; their answers arrive as events with it.
//! - **The agent's requests** (`session/request_permission`,
//!   `fs/read_text_file`, `fs/write_text_file`) arrive as events carrying
//!   the request's id; the owner answers with [`AcpClient::respond`] or
//!   [`AcpClient::respond_error`]. Terminals aren't offered, so the agent
//!   runs commands itself.
//!
//! It names no agent: the command comes from the agent's contribution.

use std::collections::{HashMap, VecDeque};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

pub type RequestId = i64;

/// How to start an agent.
#[derive(Clone, Debug, PartialEq)]
pub struct AgentCommand {
    pub program: String,
    pub args: Vec<String>,
    /// Added to the environment it inherits.
    pub env: Vec<(String, String)>,
}

/// ACP's error code for a request that needs a sign-in first
/// (`auth_required`, S21).
pub const AUTH_REQUIRED: i64 = -32000;

/// The agent's name and version, from `initialize`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AgentInfo {
    pub name: String,
    pub title: Option<String>,
    pub version: Option<String>,
}

/// A way to sign in the agent offers (`authMethods`).
#[derive(Clone, Debug, PartialEq)]
pub struct AuthMethod {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

/// A mode the agent can work in (`availableModes`), e.g. "Plan".
#[derive(Clone, Debug, PartialEq)]
pub struct Mode {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
}

/// A session's modes: the one in use and the others.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Modes {
    pub current: String,
    pub available: Vec<Mode>,
}

/// A setting of the session (`configOptions`), e.g. the model.
#[derive(Clone, Debug, PartialEq)]
pub struct ConfigOption {
    pub id: String,
    pub name: String,
    /// `model`, `mode`, `thought_level`, … (not to be relied on).
    pub category: Option<String>,
    pub current: String,
    /// (value, name, description) for a `select`.
    pub choices: Vec<(String, String, Option<String>)>,
}

/// What a tool call carries.
#[derive(Clone, Debug, PartialEq)]
pub enum ToolContent {
    /// Text (Markdown), or another content block shown as text.
    Text(String),
    /// A file changed: its path, the text before (none: a new file) and
    /// after.
    Diff {
        path: PathBuf,
        old: Option<String>,
        new: String,
    },
    /// A terminal's output (not offered, so not expected).
    Terminal(String),
}

/// A tool the agent runs (`tool_call`).
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub title: String,
    /// `read`, `edit`, `delete`, `move`, `search`, `execute`, `think`,
    /// `fetch`, `switch_mode`, `other`.
    pub kind: String,
    /// `pending`, `in_progress`, `completed`, `failed` (others kept).
    pub status: String,
    pub content: Vec<ToolContent>,
    /// Files it touches, with a line (1-based) if it says.
    pub locations: Vec<(PathBuf, Option<u32>)>,
    pub raw_input: Option<Value>,
    /// A command's output and exit code, from the terminal extension's
    /// `_meta` (`terminal_output`, `terminal_exit`; D-265).
    pub output: Option<String>,
    pub exit_code: Option<i64>,
}

/// What changed in a tool call (`tool_call_update`): only what's given.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ToolCallPatch {
    pub id: String,
    pub title: Option<String>,
    pub kind: Option<String>,
    pub status: Option<String>,
    pub content: Option<Vec<ToolContent>>,
    pub locations: Option<Vec<(PathBuf, Option<u32>)>>,
    pub raw_input: Option<Value>,
    pub output: Option<String>,
    pub exit_code: Option<i64>,
}

impl ToolCall {
    /// Apply an update.
    pub fn apply(&mut self, p: &ToolCallPatch) {
        if let Some(t) = &p.title {
            self.title = t.clone();
        }
        if let Some(k) = &p.kind {
            self.kind = k.clone();
        }
        if let Some(s) = &p.status {
            self.status = s.clone();
        }
        if let Some(c) = &p.content {
            self.content = c.clone();
        }
        if let Some(l) = &p.locations {
            self.locations = l.clone();
        }
        if p.output.is_some() {
            self.output = p.output.clone();
        }
        if p.exit_code.is_some() {
            self.exit_code = p.exit_code;
        }
        if p.raw_input.is_some() {
            self.raw_input = p.raw_input.clone();
        }
    }
}

/// A step of the agent's plan.
#[derive(Clone, Debug, PartialEq)]
pub struct PlanEntry {
    pub content: String,
    /// `high`, `medium`, `low`.
    pub priority: String,
    /// `pending`, `in_progress`, `completed`.
    pub status: String,
}

/// A choice in a permission request.
#[derive(Clone, Debug, PartialEq)]
pub struct PermissionOption {
    pub id: String,
    pub name: String,
    /// `allow_once`, `allow_always`, `reject_once`, `reject_always`.
    pub kind: String,
}

/// A slash command the agent offers: its name (without `/`), what it does,
/// and a hint for what follows it (`[<target>]`, empty if it takes
/// nothing; ACP's `input.hint`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
    pub hint: String,
}

/// What a session reports as it works (`session/update`).
#[derive(Clone, Debug, PartialEq)]
pub enum SessionUpdate {
    UserChunk(String),
    /// A picture in your message, sent inline (base64, decoded here, off
    /// the UI thread): a replayed session's pasted image (D-1137).
    UserImage {
        mime: String,
        data: Vec<u8>,
    },
    AgentChunk(String),
    /// A picture in the agent's message, sent inline (base64, decoded
    /// here): shown as the agent's own pictures are (D-1797660549).
    AgentImage {
        mime: String,
        data: Vec<u8>,
    },
    ThoughtChunk(String),
    ToolCall(ToolCall),
    ToolCallUpdate(ToolCallPatch),
    Plan(Vec<PlanEntry>),
    ModeChanged(String),
    ConfigChanged(Vec<ConfigOption>),
    /// The session's title (`None`: cleared).
    Title(Option<String>),
    /// Context used and its size, in tokens; what the session has cost
    /// (amount, currency) if it says; and its `_meta` (agents' own
    /// extras, such as account limits, read by their contribution).
    Usage {
        used: u64,
        size: u64,
        cost: Option<(f64, String)>,
        meta: Value,
    },
    /// Slash commands.
    Commands(Vec<SlashCommand>),
    /// The agent compacting the session's context (`compaction_update`):
    /// `in_progress`, then `completed`, `failed` or `cancelled`; a failure's
    /// error if it gave one. A loaded session replays each as `completed`.
    Compaction {
        id: String,
        status: String,
        error: Option<String>,
    },
    /// Anything else, by its `sessionUpdate`.
    Other(String),
}

/// What the client hears.
#[derive(Clone, Debug, PartialEq)]
pub enum AcpEvent {
    Initialized {
        agent: AgentInfo,
        load_session: bool,
        /// Prompts may embed a resource's text (`promptCapabilities`).
        embedded_context: bool,
        /// Sessions can be deleted (`sessionCapabilities.delete`).
        delete_session: bool,
        /// Sessions can be forked (`sessionCapabilities.fork`; D-265).
        fork_session: bool,
        /// Sessions take a client's system prompt
        /// (`sessionCapabilities.systemPrompt`; D-322).
        system_prompt: bool,
        /// It calls MCP servers the client serves (`mcpCapabilities.acp`).
        mcp_servers: bool,
        auth_methods: Vec<AuthMethod>,
    },
    /// `session/new` or `session/load` answered.
    Session {
        request: RequestId,
        session_id: Option<String>,
        modes: Option<Modes>,
        config: Vec<ConfigOption>,
    },
    Update {
        session_id: String,
        update: SessionUpdate,
        /// The update's `_meta`: agents' own fields, e.g. which subagent
        /// made it (read by the agent's contribution; D-368).
        meta: Value,
        /// The message a chunk belongs to (ACP's `messageId`), if the
        /// agent says: a new id is a new message (D-1091).
        message_id: Option<String>,
    },
    /// A request to an MCP server the client serves over this connection
    /// (MCP-over-ACP, `mcp/message`; D-368). Answer with
    /// [`AcpClient::respond_mcp`].
    McpRequest {
        id: Value,
        session_id: Option<String>,
        server_id: String,
        /// The MCP method (`server/discover`, `tools/list`, `tools/call`).
        method: String,
        params: Value,
        tool_call_id: Option<String>,
    },
    /// A prompt's turn ended: `end_turn`, `max_tokens`,
    /// `max_turn_requests`, `refusal`, `cancelled`.
    PromptDone {
        request: RequestId,
        stop_reason: String,
    },
    /// Another request answered without anything to report (a mode set).
    Done { request: RequestId, result: Value },
    RequestFailed {
        request: RequestId,
        message: String,
        /// The error's code: [`AUTH_REQUIRED`] when the agent needs a
        /// sign-in first (S21).
        code: i64,
    },
    /// The agent asks before running a tool: answer with
    /// [`AcpClient::respond_permission`].
    Permission {
        id: Value,
        session_id: String,
        tool_call: ToolCallPatch,
        options: Vec<PermissionOption>,
    },
    /// The agent reads a file (from an editor's text if it's open; line
    /// 1-based, and a number of lines): answer `{"content": …}`.
    ReadFile {
        id: Value,
        session_id: String,
        path: PathBuf,
        line: Option<u32>,
        limit: Option<u32>,
    },
    /// The agent writes a file (all of it): answer `{}`.
    WriteFile {
        id: Value,
        session_id: String,
        path: PathBuf,
        content: String,
    },
    /// The agent asks the user to fill in a form (`elicitation/create`,
    /// form mode; D-322): a coding agent's questions. Answer with
    /// [`AcpClient::respond_elicitation`].
    Elicitation {
        id: Value,
        session_id: String,
        tool_call_id: Option<String>,
        message: String,
        fields: Vec<ElicitField>,
    },
    /// The agent no longer wants an answer to its request `id`
    /// (`$/cancel_request`): close what asks it.
    Withdrawn { id: Value },
    /// The agent ended (or couldn't start): the end of what it printed.
    Exited { stderr: String },
}

/// The text of a content block (Markdown for text; a link or a mark for
/// others).
pub fn content_text(v: &Value) -> String {
    match v["type"].as_str().unwrap_or("") {
        "text" => v["text"].as_str().unwrap_or("").to_string(),
        "resource_link" => format!(
            "[{}]({})",
            v["name"].as_str().or(v["uri"].as_str()).unwrap_or(""),
            v["uri"].as_str().unwrap_or("")
        ),
        "resource" => v["resource"]["text"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| v["resource"]["uri"].as_str().unwrap_or("").to_string()),
        "image" => "[image]".into(),
        "audio" => "[audio]".into(),
        other => format!("[{other}]"),
    }
}

/// An `image` block's picture, when it carries one inline: its MIME type
/// and bytes.
fn inline_image(v: &Value) -> Option<(String, Vec<u8>)> {
    use base64::Engine;
    if v["type"].as_str() != Some("image") {
        return None;
    }
    let data = v["data"].as_str().filter(|d| !d.is_empty())?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data.trim())
        .ok()?;
    Some((v["mimeType"].as_str().unwrap_or("").to_string(), bytes))
}

fn opt_str(v: &Value) -> Option<String> {
    v.as_str().map(str::to_string)
}

fn locations(v: &Value) -> Vec<(PathBuf, Option<u32>)> {
    v.as_array().map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|l| {
                Some((
                    PathBuf::from(l["path"].as_str()?),
                    l["line"].as_u64().map(|n| n as u32),
                ))
            })
            .collect()
    })
}

fn tool_content(v: &Value) -> Vec<ToolContent> {
    v.as_array().map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|c| match c["type"].as_str()? {
                "content" => Some(ToolContent::Text(content_text(&c["content"]))),
                "diff" => Some(ToolContent::Diff {
                    path: PathBuf::from(c["path"].as_str()?),
                    old: opt_str(&c["oldText"]),
                    new: c["newText"].as_str().unwrap_or("").to_string(),
                }),
                "terminal" => Some(ToolContent::Terminal(
                    c["terminalId"].as_str().unwrap_or("").to_string(),
                )),
                _ => None,
            })
            .collect()
    })
}

fn patch(v: &Value) -> ToolCallPatch {
    ToolCallPatch {
        id: v["toolCallId"].as_str().unwrap_or("").to_string(),
        title: opt_str(&v["title"]),
        kind: opt_str(&v["kind"]),
        status: opt_str(&v["status"]),
        content: v.get("content").filter(|c| !c.is_null()).map(tool_content),
        locations: v.get("locations").filter(|c| !c.is_null()).map(locations),
        raw_input: v.get("rawInput").filter(|c| !c.is_null()).cloned(),
        output: v["_meta"]["terminal_output"]["data"]
            .as_str()
            .map(str::to_string),
        exit_code: v["_meta"]["terminal_exit"]["exit_code"].as_i64(),
    }
}

/// A session's modes from `{currentModeId, availableModes}`.
pub fn modes(v: &Value) -> Option<Modes> {
    Some(Modes {
        current: v["currentModeId"].as_str()?.to_string(),
        available: v["availableModes"].as_array().map_or_else(Vec::new, |a| {
            a.iter()
                .filter_map(|m| {
                    Some(Mode {
                        id: m["id"].as_str()?.to_string(),
                        name: m["name"].as_str().unwrap_or("").to_string(),
                        description: opt_str(&m["description"]),
                    })
                })
                .collect()
        }),
    })
}

/// A session's settings from `configOptions` (flat or grouped choices).
pub fn config_options(v: &Value) -> Vec<ConfigOption> {
    v.as_array().map_or_else(Vec::new, |a| {
        a.iter()
            .filter_map(|o| {
                let choice = |c: &Value| {
                    Some((
                        c["value"].as_str()?.to_string(),
                        c["name"].as_str().unwrap_or("").to_string(),
                        opt_str(&c["description"]),
                    ))
                };
                let choices = o["options"].as_array().map_or_else(Vec::new, |opts| {
                    opts.iter()
                        .flat_map(|c| match c["options"].as_array() {
                            Some(group) => group.iter().filter_map(choice).collect::<Vec<_>>(),
                            None => choice(c).into_iter().collect(),
                        })
                        .collect()
                });
                Some(ConfigOption {
                    id: o["id"].as_str()?.to_string(),
                    name: o["name"].as_str().unwrap_or("").to_string(),
                    category: opt_str(&o["category"]),
                    current: match &o["currentValue"] {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    },
                    choices,
                })
            })
            .collect()
    })
}

/// Decode a `session/update`'s `update`.
pub fn session_update(u: &Value) -> SessionUpdate {
    let kind = u["sessionUpdate"].as_str().unwrap_or("");
    match kind {
        "user_message_chunk" => match inline_image(&u["content"]) {
            Some((mime, data)) => SessionUpdate::UserImage { mime, data },
            None => SessionUpdate::UserChunk(content_text(&u["content"])),
        },
        "compaction_update" => SessionUpdate::Compaction {
            id: u["compactionId"].as_str().unwrap_or("").to_string(),
            status: u["status"].as_str().unwrap_or("in_progress").to_string(),
            error: opt_str(&u["error"]),
        },
        "agent_message_chunk" => match inline_image(&u["content"]) {
            Some((mime, data)) => SessionUpdate::AgentImage { mime, data },
            None => SessionUpdate::AgentChunk(content_text(&u["content"])),
        },
        "agent_thought_chunk" => SessionUpdate::ThoughtChunk(content_text(&u["content"])),
        "tool_call" => {
            let p = patch(u);
            SessionUpdate::ToolCall(ToolCall {
                id: p.id,
                title: p.title.unwrap_or_default(),
                kind: p.kind.unwrap_or_else(|| "other".into()),
                status: p.status.unwrap_or_else(|| "pending".into()),
                content: p.content.unwrap_or_default(),
                locations: p.locations.unwrap_or_default(),
                raw_input: p.raw_input,
                output: p.output,
                exit_code: p.exit_code,
            })
        }
        "tool_call_update" => SessionUpdate::ToolCallUpdate(patch(u)),
        "plan" => SessionUpdate::Plan(u["entries"].as_array().map_or_else(Vec::new, |a| {
            a.iter()
                .map(|e| PlanEntry {
                    content: e["content"].as_str().unwrap_or("").to_string(),
                    priority: e["priority"].as_str().unwrap_or("medium").to_string(),
                    status: e["status"].as_str().unwrap_or("pending").to_string(),
                })
                .collect()
        })),
        "current_mode_update" => {
            SessionUpdate::ModeChanged(u["currentModeId"].as_str().unwrap_or("").to_string())
        }
        "config_option_update" => SessionUpdate::ConfigChanged(config_options(&u["configOptions"])),
        "session_info_update" => SessionUpdate::Title(opt_str(&u["title"])),
        "usage_update" => SessionUpdate::Usage {
            used: u["used"].as_u64().unwrap_or(0),
            size: u["size"].as_u64().unwrap_or(0),
            cost: u["cost"]["amount"].as_f64().map(|a| {
                (
                    a,
                    u["cost"]["currency"].as_str().unwrap_or("USD").to_string(),
                )
            }),
            meta: u.get("_meta").cloned().unwrap_or(Value::Null),
        },
        "available_commands_update" => SessionUpdate::Commands(
            u["availableCommands"]
                .as_array()
                .map_or_else(Vec::new, |a| {
                    a.iter()
                        .filter_map(|c| {
                            Some(SlashCommand {
                                name: c["name"].as_str()?.to_string(),
                                description: c["description"].as_str().unwrap_or("").to_string(),
                                hint: c["input"]["hint"].as_str().unwrap_or("").to_string(),
                            })
                        })
                        .collect()
                }),
        ),
        other => SessionUpdate::Other(other.to_string()),
    }
}

/// A field of an elicitation's form (D-322), in the form's order.
#[derive(Clone, Debug, PartialEq)]
pub struct ElicitField {
    /// Its key in the answer's `content`.
    pub key: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub kind: FieldKind,
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum FieldKind {
    /// One of `options` (a string with `oneOf`/`enum`), or several (an
    /// array whose `items` have `anyOf`/`enum`).
    Choice {
        options: Vec<ElicitOption>,
        multi: bool,
    },
    Text,
    Bool,
    Number,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ElicitOption {
    /// What's answered.
    pub value: String,
    pub title: String,
    pub description: Option<String>,
}

/// How the user answered a form.
#[derive(Clone, Debug, PartialEq)]
pub enum ElicitAnswer {
    /// Submitted: each field's value by key.
    Accept(serde_json::Map<String, Value>),
    /// Skipped: the agent goes on without an answer.
    Decline,
    /// Dismissed with the turn (or the agent gone): the request aborts.
    Cancel,
}

/// An enum's options: `oneOf`/`anyOf` of `{const, title, description}`,
/// else `enum` (with `enumNames`).
fn enum_options(v: &Value) -> Option<Vec<ElicitOption>> {
    if let Some(a) = v["oneOf"].as_array().or_else(|| v["anyOf"].as_array()) {
        return Some(
            a.iter()
                .filter_map(|o| {
                    let value = match &o["const"] {
                        Value::String(s) => s.clone(),
                        Value::Null => return None,
                        other => other.to_string(),
                    };
                    Some(ElicitOption {
                        title: opt_str(&o["title"]).unwrap_or_else(|| value.clone()),
                        description: opt_str(&o["description"]),
                        value,
                    })
                })
                .collect(),
        );
    }
    let names = v["enumNames"].as_array();
    v["enum"].as_array().map(|a| {
        a.iter()
            .enumerate()
            .filter_map(|(i, o)| {
                let value = o.as_str()?.to_string();
                Some(ElicitOption {
                    title: names
                        .and_then(|n| n.get(i))
                        .and_then(|t| t.as_str())
                        .map_or_else(|| value.clone(), str::to_string),
                    description: None,
                    value,
                })
            })
            .collect()
    })
}

/// `s` split into text and numbers, for ordering keys naturally.
fn natural_key(s: &str) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = Vec::new();
    let mut text = String::new();
    let mut num: Option<u64> = None;
    for c in s.chars() {
        if let Some(d) = c.to_digit(10) {
            num = Some(
                num.unwrap_or(0)
                    .saturating_mul(10)
                    .saturating_add(u64::from(d)),
            );
        } else {
            if let Some(n) = num.take() {
                out.push((std::mem::take(&mut text), n));
            }
            text.push(c);
        }
    }
    out.push((text, num.unwrap_or(0)));
    out
}

/// A form's fields from its `requestedSchema`, in order.
pub fn elicit_fields(schema: &Value) -> Vec<ElicitField> {
    let required: Vec<&str> = schema["required"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let Some(props) = schema["properties"].as_object() else {
        return Vec::new();
    };
    // JSON objects come keyed in sorted order here (no `preserve_order`):
    // numbers in keys compared as numbers, so `question_10` follows
    // `question_9` and each `question_N_custom` its `question_N`.
    let mut keys: Vec<&String> = props.keys().collect();
    keys.sort_by_key(|k| natural_key(k));
    keys.into_iter()
        .map(|k| (k, &props[k]))
        .map(|(key, v)| {
            let kind = match v["type"].as_str() {
                Some("array") => match enum_options(&v["items"]) {
                    Some(options) => FieldKind::Choice {
                        options,
                        multi: true,
                    },
                    None => FieldKind::Text,
                },
                Some("boolean") => FieldKind::Bool,
                Some("number" | "integer") => FieldKind::Number,
                _ => match enum_options(v) {
                    Some(options) => FieldKind::Choice {
                        options,
                        multi: false,
                    },
                    None => FieldKind::Text,
                },
            };
            ElicitField {
                key: key.clone(),
                title: opt_str(&v["title"]),
                description: opt_str(&v["description"]),
                kind,
                required: required.contains(&key.as_str()),
            }
        })
        .collect()
}

/// What a request was, to decode its answer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Pending {
    Initialize,
    Session,
    Prompt,
    Other,
}

struct Shared {
    pending: Mutex<HashMap<RequestId, Pending>>,
    next_id: AtomicI64,
    /// The agent takes a client's system prompt (D-322).
    system_prompt: std::sync::atomic::AtomicBool,
    /// The agent calls MCP servers the client serves over the connection
    /// (`mcpCapabilities.acp`; D-368).
    mcp_acp: std::sync::atomic::AtomicBool,
    /// It connects to MCP servers over HTTP and SSE itself
    /// (`mcpCapabilities.http`, `.sse`; D-694). Every agent runs stdio
    /// ones.
    mcp_http: std::sync::atomic::AtomicBool,
    mcp_sse: std::sync::atomic::AtomicBool,
}

/// Decode one message from the agent; `None` for what isn't reported.
fn handle(msg: &Value, shared: &Shared) -> Option<AcpEvent> {
    let method = msg["method"].as_str();
    match (method, msg.get("id")) {
        // A request from the agent.
        (Some(method), Some(id)) => {
            let p = &msg["params"];
            let session_id = p["sessionId"].as_str().unwrap_or("").to_string();
            match method {
                "session/request_permission" => Some(AcpEvent::Permission {
                    id: id.clone(),
                    session_id,
                    tool_call: patch(&p["toolCall"]),
                    options: p["options"].as_array().map_or_else(Vec::new, |a| {
                        a.iter()
                            .filter_map(|o| {
                                Some(PermissionOption {
                                    id: o["optionId"].as_str()?.to_string(),
                                    name: o["name"].as_str().unwrap_or("").to_string(),
                                    kind: o["kind"].as_str().unwrap_or("").to_string(),
                                })
                            })
                            .collect()
                    }),
                }),
                "fs/read_text_file" => Some(AcpEvent::ReadFile {
                    id: id.clone(),
                    session_id,
                    path: PathBuf::from(p["path"].as_str().unwrap_or("")),
                    line: p["line"].as_u64().map(|n| n as u32),
                    limit: p["limit"].as_u64().map(|n| n as u32),
                }),
                // A form (the agent's questions; D-322). URL mode isn't
                // offered.
                "elicitation/create" if p["mode"].as_str() == Some("form") => {
                    Some(AcpEvent::Elicitation {
                        id: id.clone(),
                        session_id,
                        tool_call_id: opt_str(&p["toolCallId"]),
                        message: p["message"].as_str().unwrap_or("").to_string(),
                        fields: elicit_fields(&p["requestedSchema"]),
                    })
                }
                "mcp/message" => Some(AcpEvent::McpRequest {
                    id: id.clone(),
                    session_id: opt_str(&p["sessionId"]),
                    server_id: p["serverId"].as_str().unwrap_or("").to_string(),
                    method: p["method"].as_str().unwrap_or("").to_string(),
                    params: p["params"].clone(),
                    tool_call_id: opt_str(&p["toolCallId"]),
                }),
                "fs/write_text_file" => Some(AcpEvent::WriteFile {
                    id: id.clone(),
                    session_id,
                    path: PathBuf::from(p["path"].as_str().unwrap_or("")),
                    content: p["content"].as_str().unwrap_or("").to_string(),
                }),
                _ => None,
            }
        }
        // A notification.
        (Some("session/update"), None) => {
            let p = &msg["params"];
            Some(AcpEvent::Update {
                session_id: p["sessionId"].as_str().unwrap_or("").to_string(),
                update: session_update(&p["update"]),
                meta: p["update"].get("_meta").cloned().unwrap_or(Value::Null),
                message_id: p["update"]["messageId"].as_str().map(str::to_string),
            })
        }
        // A request of the agent's withdrawn (D-322).
        (Some("$/cancel_request"), None) => Some(AcpEvent::Withdrawn {
            id: msg["params"]["requestId"].clone(),
        }),
        (Some(_), None) => None,
        // An answer to one of ours.
        (None, Some(id)) => {
            let id = id.as_i64()?;
            let kind = shared.pending.lock().unwrap().remove(&id)?;
            if let Some(e) = msg.get("error") {
                return Some(AcpEvent::RequestFailed {
                    request: id,
                    message: e["message"].as_str().unwrap_or("error").to_string(),
                    code: e["code"].as_i64().unwrap_or(0),
                });
            }
            let r = &msg["result"];
            Some(match kind {
                Pending::Initialize => AcpEvent::Initialized {
                    agent: AgentInfo {
                        name: r["agentInfo"]["name"]
                            .as_str()
                            .unwrap_or("agent")
                            .to_string(),
                        title: opt_str(&r["agentInfo"]["title"]),
                        version: opt_str(&r["agentInfo"]["version"]),
                    },
                    load_session: r["agentCapabilities"]["loadSession"]
                        .as_bool()
                        .unwrap_or(false),
                    embedded_context:
                        r["agentCapabilities"]["promptCapabilities"]["embeddedContext"]
                            .as_bool()
                            .unwrap_or(false),
                    delete_session: r["agentCapabilities"]["sessionCapabilities"]["delete"]
                        .is_object(),
                    fork_session: r["agentCapabilities"]["sessionCapabilities"]["fork"].is_object(),
                    system_prompt: {
                        let on = r["agentCapabilities"]["sessionCapabilities"]["systemPrompt"]
                            .is_object();
                        shared.system_prompt.store(on, Ordering::Relaxed);
                        on
                    },
                    mcp_servers: {
                        let caps = &r["agentCapabilities"]["mcpCapabilities"];
                        let on = caps["acp"].as_bool().unwrap_or(false);
                        shared.mcp_acp.store(on, Ordering::Relaxed);
                        shared
                            .mcp_http
                            .store(caps["http"].as_bool().unwrap_or(false), Ordering::Relaxed);
                        shared
                            .mcp_sse
                            .store(caps["sse"].as_bool().unwrap_or(false), Ordering::Relaxed);
                        on
                    },
                    auth_methods: r["authMethods"].as_array().map_or_else(Vec::new, |a| {
                        a.iter()
                            .filter_map(|m| {
                                Some(AuthMethod {
                                    id: m["id"].as_str()?.to_string(),
                                    name: m["name"].as_str().unwrap_or("").to_string(),
                                    description: opt_str(&m["description"]),
                                })
                            })
                            .collect()
                    }),
                },
                Pending::Session => AcpEvent::Session {
                    request: id,
                    session_id: opt_str(&r["sessionId"]),
                    modes: modes(&r["modes"]),
                    config: config_options(&r["configOptions"]),
                },
                Pending::Prompt => AcpEvent::PromptDone {
                    request: id,
                    stop_reason: r["stopReason"].as_str().unwrap_or("end_turn").to_string(),
                },
                Pending::Other => AcpEvent::Done {
                    request: id,
                    result: r.clone(),
                },
            })
        }
        (None, None) => None,
    }
}

/// A message as the trace shows it: the MCP servers' environment
/// variables' and headers' values hidden, since they hold secrets (tokens,
/// API keys; D-867).
fn redacted(msg: &Value) -> Value {
    let mut m = msg.clone();
    if let Some(servers) = m
        .get_mut("params")
        .and_then(|p| p.get_mut("mcpServers"))
        .and_then(Value::as_array_mut)
    {
        for s in servers {
            for key in ["env", "headers"] {
                if let Some(list) = s.get_mut(key).and_then(Value::as_array_mut) {
                    for v in list {
                        if let Some(o) = v.as_object_mut() {
                            o.insert("value".into(), Value::String("…".into()));
                        }
                    }
                }
            }
        }
    }
    m
}

fn trace() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("OXIDE_ACP_TRACE").is_some())
}

/// A running agent.
pub struct AcpClient {
    out: Sender<Value>,
    events: Receiver<AcpEvent>,
    shared: Arc<Shared>,
    child: Mutex<Child>,
    /// Text appended to the agent's system prompt in its sessions, if it
    /// takes one (D-322).
    instructions: Mutex<Option<String>>,
    /// MCP servers the client serves to sessions started or loaded from
    /// now on: (name, server id) (D-368).
    mcp_servers: Mutex<Vec<(String, String)>>,
    /// The user's MCP servers (D-694), as `session/new` takes them, and a
    /// stdio server standing in for the client's own when the agent
    /// can't call those over the connection.
    other_mcp: Mutex<(Vec<Value>, Option<Value>)>,
}

impl AcpClient {
    /// Start the agent in `cwd` and send `initialize` (offering to read and
    /// write files; no terminals), naming the client `(name, version)`.
    /// `wake` is called (on the reader thread) whenever events are queued.
    pub fn spawn(
        cmd: &AgentCommand,
        cwd: &Path,
        (client_name, client_version): (&str, &str),
        wake: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let mut child = Command::new(&cmd.program)
            .args(&cmd.args)
            .envs(cmd.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .current_dir(cwd)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        let mut stdin = child.stdin.take().unwrap();
        let stdout = child.stdout.take().unwrap();
        let stderr = child.stderr.take().unwrap();
        let (out, out_rx) = channel::<Value>();
        let (events_tx, events) = channel();
        let shared = Arc::new(Shared {
            pending: Mutex::new(HashMap::new()),
            next_id: AtomicI64::new(0),
            system_prompt: Default::default(),
            mcp_acp: Default::default(),
            mcp_http: Default::default(),
            mcp_sse: Default::default(),
        });
        let wake = Arc::new(wake);

        // Writer: owns stdin, one message a line.
        std::thread::Builder::new()
            .name("acp-writer".into())
            .spawn(move || {
                for msg in out_rx {
                    let line = msg.to_string();
                    if trace() {
                        let shown = redacted(&msg).to_string();
                        eprintln!("acp -> {}", &shown[..shown.floor_char_boundary(400)]);
                    }
                    if writeln!(stdin, "{line}")
                        .and_then(|_| stdin.flush())
                        .is_err()
                    {
                        break;
                    }
                }
            })?;

        // Standard error: its last lines, for a failed start.
        let tail: Arc<Mutex<VecDeque<String>>> = Arc::default();
        let tail_w = tail.clone();
        std::thread::Builder::new()
            .name("acp-stderr".into())
            .spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    if trace() {
                        eprintln!("acp ! {line}");
                    }
                    let mut t = tail_w.lock().unwrap();
                    t.push_back(line);
                    if t.len() > 20 {
                        t.pop_front();
                    }
                }
            })?;

        // Reader: one message a line.
        let reader_shared = shared.clone();
        let reader_wake = wake.clone();
        std::thread::Builder::new()
            .name("acp-reader".into())
            .spawn(move || {
                let mut r = BufReader::new(stdout);
                let mut line = String::new();
                loop {
                    line.clear();
                    match r.read_line(&mut line) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => {}
                    }
                    let text = line.trim();
                    if text.is_empty() {
                        continue;
                    }
                    if trace() {
                        eprintln!("acp <- {}", &text[..text.len().min(400)]);
                    }
                    let Ok(msg) = serde_json::from_str::<Value>(text) else {
                        continue;
                    };
                    if let Some(e) = handle(&msg, &reader_shared) {
                        let _ = events_tx.send(e);
                        reader_wake();
                    }
                }
                // Give its last words a moment to arrive.
                std::thread::sleep(std::time::Duration::from_millis(50));
                let stderr = tail
                    .lock()
                    .unwrap()
                    .iter()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join("\n");
                let _ = events_tx.send(AcpEvent::Exited { stderr });
                reader_wake();
            })?;

        let client = Self {
            out,
            events,
            shared,
            child: Mutex::new(child),
            instructions: Mutex::new(None),
            mcp_servers: Mutex::new(Vec::new()),
            other_mcp: Mutex::new((Vec::new(), None)),
        };
        let id = client.next_id(Pending::Initialize);
        client.send(json!({
            "jsonrpc": "2.0", "id": id, "method": "initialize",
            "params": {
                "protocolVersion": 1,
                "clientCapabilities": {
                    "fs": { "readTextFile": true, "writeTextFile": true },
                    "terminal": false,
                    // Compactions as `compaction_update`s, not as a tool
                    // call and your message holding the summary (D-305).
                    "session": { "compaction": {} },
                    // Forms: a coding agent's questions to the user (D-322).
                    "elicitation": { "form": {} },
                    // Commands' output and exit codes in tool calls' `_meta`
                    // (the terminal extension Zed's agents use; D-265).
                    // Subagents' messages and thinking, stamped with their
                    // launch (D-1091): agents that hold them back unless
                    // asked send them.
                    "_meta": { "terminal_output": true, "subagent-transcript": true },
                },
                "clientInfo": { "name": client_name, "version": client_version },
            },
        }));
        Ok(client)
    }

    fn next_id(&self, kind: Pending) -> RequestId {
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed);
        self.shared.pending.lock().unwrap().insert(id, kind);
        id
    }

    fn send(&self, msg: Value) {
        let _ = self.out.send(msg);
    }

    fn request(&self, kind: Pending, method: &str, params: Value) -> RequestId {
        let id = self.next_id(kind);
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
        id
    }

    /// Text to append to the agent's system prompt in sessions started or
    /// loaded from now on (`systemPrompt`, append mode), for agents that
    /// take one (D-322); `None` for none.
    pub fn set_instructions(&self, text: Option<String>) {
        *self.instructions.lock().unwrap() = text.filter(|t| !t.trim().is_empty());
    }

    /// MCP servers the client serves over the connection, offered to
    /// sessions started or loaded from now on if the agent calls such
    /// servers (`mcpCapabilities.acp`): (name, server id). Their requests
    /// arrive as [`AcpEvent::McpRequest`].
    pub fn set_mcp_servers(&self, servers: Vec<(String, String)>) {
        *self.mcp_servers.lock().unwrap() = servers;
    }

    /// The user's MCP servers, as `session/new` takes them (stdio ones
    /// `{name, command, args, env}`, others with `type` `http` or `sse`),
    /// for sessions started or loaded from now on; and a stdio server to
    /// offer in place of the client's own (`set_mcp_servers`) to an agent
    /// that can't call those over the connection (D-694).
    pub fn set_other_mcp_servers(&self, servers: Vec<Value>, stand_in: Option<Value>) {
        *self.other_mcp.lock().unwrap() = (servers, stand_in);
    }

    /// Whether the agent connects to MCP servers over HTTP and over SSE
    /// itself (known once it has answered `initialize`).
    pub fn mcp_transports(&self) -> (bool, bool) {
        (
            self.shared.mcp_http.load(Ordering::Relaxed),
            self.shared.mcp_sse.load(Ordering::Relaxed),
        )
    }

    /// Answer an [`AcpEvent::McpRequest`]: the MCP result, or an MCP error
    /// (`code`, `message`) carried in a successful response, as the
    /// binding has it.
    pub fn respond_mcp(&self, id: &Value, outcome: Result<Value, (i64, String)>) {
        self.respond(
            id,
            match outcome {
                Ok(result) => json!({ "result": result }),
                Err((code, message)) => json!({ "error": { "code": code, "message": message } }),
            },
        );
    }

    /// A session request's params, with the instructions where they go.
    fn session_params(&self, mut params: Value) -> Value {
        let mut servers: Vec<Value> = Vec::new();
        let (others, stand_in) = self.other_mcp.lock().unwrap().clone();
        if self.shared.mcp_acp.load(Ordering::Relaxed) {
            servers.extend(
                self.mcp_servers
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|(name, id)| json!({ "type": "acp", "name": name, "serverId": id })),
            );
        } else if let Some(s) = stand_in {
            servers.push(s);
        }
        // The user's: stdio ones always, HTTP and SSE ones if it says it
        // takes them.
        let http = self.shared.mcp_http.load(Ordering::Relaxed);
        let sse = self.shared.mcp_sse.load(Ordering::Relaxed);
        servers.extend(others.into_iter().filter(|s| match s["type"].as_str() {
            Some("http") => http,
            Some("sse") => sse,
            _ => true,
        }));
        params["mcpServers"] = Value::Array(servers);
        if self.shared.system_prompt.load(Ordering::Relaxed)
            && let Some(t) = self.instructions.lock().unwrap().clone()
        {
            params["systemPrompt"] = json!({
                "mode": "append",
                "content": [{ "type": "text", "text": t }],
            });
        }
        params
    }

    /// Sign in with one of the agent's `authMethods` (S21): answered as
    /// [`AcpEvent::Done`], or failed.
    pub fn authenticate(&self, method_id: &str) -> RequestId {
        self.request(
            Pending::Other,
            "authenticate",
            json!({ "methodId": method_id }),
        )
    }

    /// Start a session working in `cwd` (answered as [`AcpEvent::Session`]).
    pub fn new_session(&self, cwd: &Path) -> RequestId {
        let params = self.session_params(json!({ "cwd": cwd.to_string_lossy(), "mcpServers": [] }));
        self.request(Pending::Session, "session/new", params)
    }

    /// A copy of a session as a new one (`session/fork`, D-265): answered
    /// as [`AcpEvent::Session`] with the copy's id.
    pub fn fork_session(&self, session_id: &str, cwd: &Path) -> RequestId {
        let params = self.session_params(
            json!({ "sessionId": session_id, "cwd": cwd.to_string_lossy(), "mcpServers": [] }),
        );
        self.request(Pending::Session, "session/fork", params)
    }

    /// Open a session again: the agent replays it as updates, then
    /// answers ([`AcpEvent::Session`]).
    pub fn load_session(&self, session_id: &str, cwd: &Path) -> RequestId {
        let params = self.session_params(
            json!({ "sessionId": session_id, "cwd": cwd.to_string_lossy(), "mcpServers": [] }),
        );
        self.request(Pending::Session, "session/load", params)
    }

    /// Send a message (Markdown text); the turn ends with
    /// [`AcpEvent::PromptDone`].
    pub fn prompt(&self, session_id: &str, text: &str) -> RequestId {
        self.prompt_blocks(session_id, vec![json!({ "type": "text", "text": text })])
    }

    /// Send a message of content blocks (text, `resource_link`s to files,
    /// embedded `resource`s; see [`file_link`] and [`embedded_text`]).
    pub fn prompt_blocks(&self, session_id: &str, blocks: Vec<Value>) -> RequestId {
        self.request(
            Pending::Prompt,
            "session/prompt",
            json!({ "sessionId": session_id, "prompt": blocks }),
        )
    }

    /// Delete a session the agent keeps (when it offers that).
    pub fn delete_session(&self, session_id: &str) -> RequestId {
        self.request(
            Pending::Other,
            "session/delete",
            json!({ "sessionId": session_id }),
        )
    }

    /// Stop the turn under way (a notification: the prompt then ends
    /// `cancelled`).
    pub fn cancel(&self, session_id: &str) {
        self.send(json!({
            "jsonrpc": "2.0", "method": "session/cancel",
            "params": { "sessionId": session_id },
        }));
    }

    pub fn set_mode(&self, session_id: &str, mode: &str) -> RequestId {
        self.request(
            Pending::Other,
            "session/set_mode",
            json!({ "sessionId": session_id, "modeId": mode }),
        )
    }

    /// Set a session setting (the model); answered with the settings'
    /// new state as [`AcpEvent::Done`]'s `result.configOptions`.
    pub fn set_config_option(&self, session_id: &str, id: &str, value: &str) -> RequestId {
        self.request(
            Pending::Other,
            "session/set_config_option",
            json!({ "sessionId": session_id, "configId": id, "value": value }),
        )
    }

    /// Answer one of the agent's requests.
    pub fn respond(&self, id: &Value, result: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
    }

    /// Refuse one of the agent's requests.
    pub fn respond_error(&self, id: &Value, message: &str) {
        self.send(json!({
            "jsonrpc": "2.0", "id": id,
            "error": { "code": -32603, "message": message },
        }));
    }

    /// Answer a permission request: an option chosen, or `None` (the turn
    /// was cancelled).
    pub fn respond_permission(&self, id: &Value, option: Option<&str>) {
        let outcome = match option {
            Some(o) => json!({ "outcome": "selected", "optionId": o }),
            None => json!({ "outcome": "cancelled" }),
        };
        self.respond(id, json!({ "outcome": outcome }));
    }

    /// Answer a form (D-322).
    pub fn respond_elicitation(&self, id: &Value, answer: ElicitAnswer) {
        let result = match answer {
            ElicitAnswer::Accept(content) => json!({ "action": "accept", "content": content }),
            ElicitAnswer::Decline => json!({ "action": "decline" }),
            ElicitAnswer::Cancel => json!({ "action": "cancel" }),
        };
        self.respond(id, result);
    }

    /// What arrived since the last call.
    pub fn events(&self) -> Vec<AcpEvent> {
        self.events.try_iter().collect()
    }

    /// Stop the agent.
    pub fn shutdown(&self) {
        if let Ok(mut c) = self.child.lock() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

impl Drop for AcpClient {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// A content block linking a file (`resource_link`).
pub fn file_link(path: &Path) -> Value {
    json!({
        "type": "resource_link",
        "uri": format!("file://{}", path.display()),
        "name": path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
    })
}

/// A content block carrying text from a file (an embedded `resource`;
/// `fragment` e.g. `L3-L9` for its lines).
pub fn embedded_text(path: &Path, fragment: &str, text: &str) -> Value {
    json!({
        "type": "resource",
        "resource": {
            "uri": format!("file://{}#{fragment}", path.display()),
            "mimeType": "text/plain",
            "text": text,
        },
    })
}

/// The lines `line` (1-based) on, at most `limit` of them, of `text`
/// (`fs/read_text_file`).
pub fn slice_lines(text: &str, line: Option<u32>, limit: Option<u32>) -> String {
    if line.is_none() && limit.is_none() {
        return text.to_string();
    }
    let start = line.unwrap_or(1).max(1) as usize - 1;
    let lines = text.split_inclusive('\n').skip(start);
    match limit {
        Some(n) => lines.take(n as usize).collect(),
        None => lines.collect(),
    }
}

#[cfg(test)]
mod tests;
