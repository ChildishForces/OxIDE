//! The IDE's own tools for coding agents (D-368): an MCP server that OxIDE
//! serves over each agent's ACP connection (MCP-over-ACP: `mcp/message`),
//! offered to sessions of agents that call such servers. No process, port
//! or file: an agent's MCP request arrives as an ACP request, and the
//! workbench answers it.
//!
//! The tools drive the Preview tool window (D-352): list a file's
//! previews, show one, pick its device and appearance, rebuild it and
//! read how it went. A call that starts a build answers once it's done
//! (or failed, with why), so an agent can edit, preview and read the
//! errors in one loop. The server's instructions tell the agent when to
//! use them: they're its skill.

use serde_json::{Value, json};

/// The server's name as agents see it (its tools are
/// `mcp__oxide__preview_show` and so on) and its id on the connection.
pub const SERVER_NAME: &str = "oxide";
pub const SERVER_ID: &str = "oxide-ide";

/// The tool that shows the user pictures and videos in the chat
/// (D-1797660549).
pub const SHOW_MEDIA: &str = "show_media";

/// How to use it: given to agents in a chat (not the network server's
/// clients, which have no chat to show in).
const SHOW_MEDIA_INSTRUCTIONS: &str = "`show_media` shows the user pictures and videos \
(screenshots, screen recordings, rendered images) in the chat, after what you've written so far, \
and on their phone: use it to show the result of your work when seeing it says more than \
describing it, such as a screenshot or recording of the app you changed. It takes files on this \
computer (absolute, or relative to the project); take or save the picture first.";

/// The MCP revision of the binding (MCP-over-ACP serves only this one).
const PROTOCOL: &str = "2026-07-28";

/// How to use the tools: given to the agent with the server.
const INSTRUCTIONS: &str = "Tools of the IDE the user is working in (OxIDE). \
The Preview tools drive its Preview tool window, which renders a source file's \
previews live (the preview blocks a language's UI framework defines) on a device or the computer itself. \
Use them after changing a view to check that it builds and renders: \
`preview_list` gives a file's previews, `preview_show` sends one to the window \
and waits for its build (answering with the build's errors if it fails), \
`preview_configure` picks the device and light or dark appearance, \
`preview_refresh` rebuilds from scratch, and `preview_status` says what's \
showing. The user sees the preview update as you work. Paths may be absolute \
or relative to the project.";

/// How to use the documentation tools (D-431): here and in `oxide mcp`.
pub const DOCS_INSTRUCTIONS: &str = "The Docs tools read OxIDE's own documentation, \
with the user's own shortcuts. When the user asks how to do something in OxIDE, or about \
its shortcuts, settings, tool windows, languages, agents or plugins, call `docs_search` \
with the words of the question, then `docs_read` with the best result's id \
(`page` or `page#section`), and answer from what it says rather than from memory: \
OxIDE is not IntelliJ, though it follows it. `docs_list` lists every page. \
Links in pages written `doc:id` are other pages' ids.";

/// The answer to `server/discover`.
pub fn discover() -> Value {
    json!({
        "supportedVersions": [PROTOCOL],
        "capabilities": { "tools": {} },
        "instructions": format!(
            "{} {INSTRUCTIONS} {DOCS_INSTRUCTIONS} {SHOW_MEDIA_INSTRUCTIONS}",
            crate::ide_tools::INSTRUCTIONS
        ),
        "_meta": {
            "io.modelcontextprotocol/serverInfo": {
                "name": crate::agents::CLIENT.0,
                "version": crate::agents::CLIENT.1,
            }
        },
    })
}

/// The answer to `tools/list`.
pub fn list() -> Value {
    let file = json!({
        "type": "string",
        "description": "The source file: absolute, or relative to the project.",
    });
    let mut tools = json!([
        {
            "name": "preview_list",
            "description": "List a file's previews (its preview blocks): each one's index, name and line.",
            "inputSchema": {
                "type": "object",
                "properties": { "file": file },
                "required": ["file"],
            },
            "annotations": { "readOnlyHint": true },
        },
        {
            "name": "preview_show",
            "description": "Show one of a file's previews in the IDE's Preview window and wait for it to build. Answers with the result: ready, or the build's error.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "file": file,
                    "preview": {
                        "type": ["string", "integer"],
                        "description": "The preview's name or 0-based index (default: the first).",
                    },
                },
                "required": ["file"],
            },
        },
        {
            "name": "preview_configure",
            "description": "Pick the device the Preview window shows on, and light or dark appearance; the preview rebuilds there. Without arguments, lists the devices.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "device": {
                        "type": "string",
                        "description": "A device's name or id, as preview_status lists them.",
                    },
                    "appearance": { "type": "string", "enum": ["light", "dark"], "description": "Light or dark appearance (default: as it is)." },
                },
            },
        },
        {
            "name": "preview_refresh",
            "description": "Rebuild the preview showing from scratch and wait for the result.",
            "inputSchema": { "type": "object", "properties": {} },
        },
        {
            "name": "preview_status",
            "description": "What the Preview window shows: the file, the preview, the device and appearance, the devices there are, and whether it's building, ready or failed (with why).",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        },
    ]);
    if let Some(t) = tools.as_array_mut() {
        t.extend(docs_tools());
        t.extend(crate::ide_tools::tools());
        t.push(show_media_tool());
    }
    json!({ "tools": tools })
}

/// `show_media`'s description (D-1797660549).
fn show_media_tool() -> Value {
    json!({
        "name": SHOW_MEDIA,
        "description": "Show the user pictures or videos (screenshots, screen recordings) in the chat, after your message so far, and on their phone. Answers with what was shown.",
        "inputSchema": {
            "type": "object",
            "properties": {
                "paths": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "The files: absolute, or relative to the project. Pictures (PNG, JPEG, GIF, WebP, HEIC, TIFF, SVG) or videos (MP4, MOV, M4V, WebM); at most 16.",
                },
            },
            "required": ["paths"],
        },
        "annotations": { "readOnlyHint": true },
    })
}

/// Every tool any client can be offered: a session's, and router mode's
/// own (for the reference page, D-1147).
pub fn every_tool() -> Vec<Value> {
    let mut all = list()["tools"].as_array().cloned().unwrap_or_default();
    all.extend(crate::mcp_server::router_tools());
    all
}

/// The tools as the network server (D-693) lists them: each takes
/// `projectPath` too, saying which open project it's for.
pub fn remote_list() -> Value {
    let mut v = list();
    // No chat to show pictures in.
    if let Some(t) = v["tools"].as_array_mut() {
        t.retain(|t| t["name"] != SHOW_MEDIA);
    }
    for t in v["tools"].as_array_mut().into_iter().flatten() {
        if let Some(p) = t["inputSchema"]["properties"].as_object_mut() {
            p.insert(
                "projectPath".into(),
                json!({
                    "type": "string",
                    "description": "The project's folder, when several are open in OxIDE (default: the one the client runs in; a client in no open project must name one, and with several open a client that runs in none must too).",
                }),
            );
        }
    }
    v
}

/// The network server's instructions (D-693).
pub fn remote_instructions() -> String {
    format!(
        "{} {INSTRUCTIONS} {DOCS_INSTRUCTIONS}",
        crate::ide_tools::INSTRUCTIONS
    )
}

/// The documentation tools (D-431), here and in `oxide mcp`.
pub fn docs_tools() -> Vec<Value> {
    vec![
        json!({
            "name": "docs_search",
            "description": "Search OxIDE's documentation (features, shortcuts, settings, languages, plugins). Answers with the sections that match best, each with its id and the line that matched.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "Words to find, e.g. \"compare branches\" or \"rename shortcut\". Every word must match.",
                    },
                    "limit": {
                        "type": "integer",
                        "description": "At most this many sections (default 8).",
                    },
                },
                "required": ["query"],
            },
            "annotations": { "readOnlyHint": true },
        }),
        json!({
            "name": "docs_read",
            "description": "Read a page of OxIDE's documentation as Markdown, or one of its sections.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "page": {
                        "type": "string",
                        "description": "The page's id, or `id#section`, as docs_search and docs_list give them.",
                    },
                    "section": {
                        "type": "string",
                        "description": "A section's id or heading (optional).",
                    },
                },
                "required": ["page"],
            },
            "annotations": { "readOnlyHint": true },
        }),
        json!({
            "name": "docs_list",
            "description": "List every page of OxIDE's documentation by group: its id, title and what it covers.",
            "inputSchema": { "type": "object", "properties": {} },
            "annotations": { "readOnlyHint": true },
        }),
    ]
}

/// Run a documentation tool on `docs`: its result, or `None` if `name`
/// isn't one.
pub fn docs_call(docs: &crate::docs::Docs, name: &str, args: &Value) -> Option<Value> {
    Some(match name {
        "docs_search" => {
            let q = args["query"].as_str().unwrap_or("").trim();
            if q.is_empty() {
                return Some(text("Say what to find (`query`).", true));
            }
            let limit = args["limit"].as_u64().unwrap_or(8).clamp(1, 30) as usize;
            text(docs.search_markdown(q, limit), false)
        }
        "docs_read" => {
            let page = args["page"].as_str().unwrap_or("").trim();
            if page.is_empty() {
                return Some(text(
                    "Say which page (`page`); `docs_list` gives their ids.",
                    true,
                ));
            }
            match docs.read_markdown(page, args["section"].as_str()) {
                Ok(md) => text(md, false),
                Err(e) => text(e, true),
            }
        }
        "docs_list" => text(docs.index_markdown(), false),
        _ => return None,
    })
}

/// A tool's result: text, and whether it's an error.
pub fn text(text: impl Into<String>, error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": text.into() }],
        "isError": error,
    })
}

/// Who called a tool: an agent in a session (over ACP), or a client of
/// the IDE's network server (S11, `mcp_server`), by its call's number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    Agent(usize),
    Remote(u64),
}

/// A call of one of the tools, for the workbench to run.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    /// Who called, and the request to answer.
    pub from: Caller,
    /// The session whose agent called, by its id, when the agent says.
    pub session: Option<String>,
    pub id: Value,
    pub name: String,
    pub arguments: Value,
}

/// A `tools/call`'s tool and arguments.
pub fn call_of(params: &Value) -> (String, Value) {
    (
        params["name"].as_str().unwrap_or("").to_string(),
        params
            .get("arguments")
            .cloned()
            .unwrap_or_else(|| json!({})),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_describes_itself_and_its_tools() {
        let d = discover();
        assert_eq!(d["supportedVersions"][0], PROTOCOL);
        assert!(d["capabilities"]["tools"].is_object());
        assert!(d["instructions"].as_str().unwrap().contains("preview_show"));
        let tools = list();
        let names: Vec<&str> = tools["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"get_file_problems") && names.contains(&"git_status"));
        assert_eq!(
            names[..8],
            [
                "preview_list",
                "preview_show",
                "preview_configure",
                "preview_refresh",
                "preview_status",
                "docs_search",
                "docs_read",
                "docs_list"
            ]
        );
        for t in tools["tools"].as_array().unwrap() {
            assert_eq!(t["inputSchema"]["type"], "object");
        }
        // Showing pictures (D-1797660549): in a session, with how to use
        // it; not to the network server's clients.
        assert!(names.contains(&SHOW_MEDIA));
        assert!(d["instructions"].as_str().unwrap().contains("`show_media`"));
        assert!(
            !remote_list()["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["name"] == SHOW_MEDIA)
        );
        let (name, args) =
            call_of(&json!({ "name": "preview_show", "arguments": { "file": "a" } }));
        assert_eq!(
            (name.as_str(), &args["file"]),
            ("preview_show", &json!("a"))
        );
    }
}
