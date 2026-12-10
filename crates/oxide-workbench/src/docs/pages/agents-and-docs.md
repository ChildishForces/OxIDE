---
id: agents-and-docs
title: Ask your agent about OxIDE
group: Start
order: 3
summary: How coding agents read this documentation, inside OxIDE and from a terminal, through three MCP tools.
---
Everything in this documentation is available to coding agents. Ask one "how do I run just the failing tests?" or "what's the shortcut for Search Everywhere?" and it looks the answer up here instead of guessing. The shortcuts it gets are yours, including any you've changed.

Agents read the documentation through three MCP tools:

| Tool | What it does |
|---|---|
| `docs_search` | Finds the sections that answer a question, best first, each with the line that matched. |
| `docs_read` | Reads a page by its id, or one of its sections (`git#branches`). |
| `docs_list` | Lists every page by group, with its id and what it covers. |

## Agents inside OxIDE

An agent session started in OxIDE ({{action:agents.newSession}}) gets the IDE's own MCP server, `oxide`, if the agent supports MCP servers. The documentation tools are part of it, next to the Preview tools, so there's nothing to set up: ask the agent about OxIDE in its chat. See [Coding agents](doc:coding-agents).

## Agents in a terminal or another app

An agent that runs outside OxIDE (in a terminal, or in another editor) reaches the documentation through `oxide mcp`. It's the same binary as the IDE, run as an MCP server over standard input and output. Add it to your agent's MCP servers once, with this command and argument:

```sh
"{{oxide}}" mcp
```

Most agents take a JSON entry like this one (the name, `oxide-docs`, is yours to choose):

```json
{
  "mcpServers": {
    "oxide-docs": {
      "command": "{{oxide}}",
      "args": ["mcp"]
    }
  }
}
```

The path above is where this copy of OxIDE is. If you move the app, add the server again with its new path.

With **Settings ▸ Tools ▸ MCP Server** on, `oxide mcp` connects to the running OxIDE instead, and the agent gets all of the IDE's tools besides the documentation; **Auto-Configure** there adds it for you to the command-line tools of the coding agents OxIDE has. See [The IDE's MCP server](doc:mcp-server).

## Where the answers come from

`oxide mcp` serves the documentation as OxIDE last showed it: each time OxIDE starts, and when you change a shortcut or a plugin, it saves its pages to `docs.json` in its data folder (on macOS, `~/Library/Application Support/OxIDE`). Agents therefore get your shortcuts and your plugins' pages. Before OxIDE has run once, `oxide mcp` serves the documentation built in, with the default shortcuts.

## Good questions to ask

- "In OxIDE, how do I …?" Agents search by the words in your question, so name the feature if you know it.
- "What's the shortcut for …?" The answer comes from the [actions reference](doc:reference-actions).
- "Which setting controls …?" The answer comes from the [settings reference](doc:reference-settings), with the setting's key in `settings.toml`.
- "Which tool would let you …?" Agents can read the [MCP tools reference](doc:reference-mcp-tools) for every tool the IDE offers them and its parameters.
- "How do I write a plugin that adds a language?" See [Plugins](doc:plugins).
