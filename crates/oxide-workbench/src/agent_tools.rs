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

/// The answer to `server/discover`.
pub fn discover() -> Value {
    json!({
        "supportedVersions": [PROTOCOL],
        "capabilities": { "tools": {} },
        "instructions": INSTRUCTIONS,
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
    json!({ "tools": [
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
                    "appearance": { "type": "string", "enum": ["light", "dark"] },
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
    ]})
}

/// A tool's result: text, and whether it's an error.
pub fn text(text: impl Into<String>, error: bool) -> Value {
    json!({
        "content": [{ "type": "text", "text": text.into() }],
        "isError": error,
    })
}

/// A call of one of the tools, for the workbench to run.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    /// The agent (its index) and the request to answer.
    pub agent: usize,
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
        assert_eq!(
            names,
            [
                "preview_list",
                "preview_show",
                "preview_configure",
                "preview_refresh",
                "preview_status"
            ]
        );
        for t in tools["tools"].as_array().unwrap() {
            assert_eq!(t["inputSchema"]["type"], "object");
        }
        let (name, args) =
            call_of(&json!({ "name": "preview_show", "arguments": { "file": "a" } }));
        assert_eq!(
            (name.as_str(), &args["file"]),
            ("preview_show", &json!("a"))
        );
    }
}
