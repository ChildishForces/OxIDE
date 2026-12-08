---
id: agent-claude
title: Claude Code and OxIDE
group: Agents
order: 71
summary: Using Claude Code in OxIDE's agent chat, and letting Claude Code in a terminal answer questions about OxIDE.
---
Claude Code works with OxIDE in two ways. It can run inside OxIDE, in the agent chat. Or it can run in a terminal (OxIDE's own, or any other) and still read OxIDE's documentation.

## Claude Code inside OxIDE

OxIDE runs Claude Code through its ACP adapter (`claude-agent-acp`), using your own Claude sign-in. If the adapter isn't installed, OxIDE fetches and runs it with the project's package manager as each session starts: the one chosen in **Settings ▸ Languages & Frameworks ▸ JavaScript Runtime ▸ Package manager**, or the one the project's lockfile names (`bunx` in a Bun project; see [Choosing the package manager](doc:profile-typescript#choosing-the-package-manager)), else `npx`. So Node, or another JavaScript package manager, needs to be installed. Turn Claude Code on or off in **Settings ▸ Tools ▸ AI Agents**, then start a session with {{action:agents.newSession}}. See [Coding agents](doc:coding-agents) for the chat itself.

A session inside OxIDE gets the IDE's own tools: the Preview tools and the documentation tools (`mcp__oxide__docs_search`, `mcp__oxide__docs_read`, `mcp__oxide__docs_list`). Ask "how do I … in OxIDE?" and Claude looks it up. There's nothing to set up.

## Claude Code in a terminal

Add OxIDE's documentation server to Claude Code once, for every project:

```sh
claude mcp add --scope user oxide-docs -- "{{oxide}}" mcp
```

The path is this copy of OxIDE's. Run `claude mcp list` to check the server connects, and `/mcp` inside Claude Code to see its tools. Then ask Claude Code about OxIDE in any session ("what's OxIDE's shortcut for Go to Class?"). It calls `docs_search` and `docs_read` and answers from these pages, with your own shortcuts.

To share the server with a project's team instead, use `--scope project`, which writes it to the project's `.mcp.json`. Everyone's OxIDE has to be at the same path for that.

## Telling Claude when to use it

Claude Code reads the server's instructions, which say to look things up for questions about OxIDE. To make sure it does in a project, add a line to the project's `CLAUDE.md`:

```markdown
For questions about the OxIDE IDE (features, shortcuts, settings), use the oxide-docs tools.
```

## If the tools don't show

- **The server fails to start:** run `"{{oxide}}" mcp` in a terminal. It should wait silently for input (press ⌃D to end it). If the path is wrong (the app moved), remove the server with `claude mcp remove oxide-docs --scope user` and add it again.
- **The shortcuts are the defaults, not yours:** `oxide mcp` reads what OxIDE last saved, so open OxIDE once. See [Ask your agent about OxIDE](doc:agents-and-docs#where-the-answers-come-from).

## All the IDE's tools in Claude Code

With **Settings ▸ Tools ▸ MCP Server** on, **Auto-Configure** beside Claude Code adds the server to your user scope (`mcpServers` in `~/.claude.json`) as `oxide-ide`, and **Remove** takes it out; restart Claude Code to load it. It then has every tool of [the IDE's MCP server](doc:mcp-server), not only the documentation. When you start `claude` in OxIDE's Terminal without it, a banner there offers to configure it. Sessions inside OxIDE don't need it: they have the tools already.

The prompt's **+ ▸ Skills…** lists your skills (`~/.claude/skills`) and the project's (`.claude/skills`).
