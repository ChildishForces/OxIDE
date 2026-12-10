# ADR 0014: Coding agents (Claude Code first) over ACP

- **Status:** accepted (maintainer, 2026-11-24). The maintainer chose ACP, a mode picker with inline approvals, applied edits with a reviewable diff, and sessions per project in OxIDE's data folder; each was the recommended option. Logged as D-259.
- **Builds on:** D-065 (rust-analyzer out of process, the model for running a tool we don't own), D-070/ADR 0006 (platform crates name no tool; contributions do), ADR 0013 (windows), D-219 (Local History).

## Context

The maintainer asked for an AI agent experience: a panel (right side) to configure agents; a button to start a new session or pick an existing one (sessions persist across launches, but are not stored in the project folder); a session opens as a tab in the editor area, with a chat interface like JetBrains Air's. Only Claude Code is required for now.

**JetBrains Air** (researched 2026-11-24, from its docs; the launch blog post was unreachable) is a workspace for running coding agents, not an AI service of its own:
- It talks to agents over the **Agent Client Protocol (ACP)**.
- Sessions open in editor tabs and are listed in an Agent Sessions tool window, newest first, named after their first prompt.
- The composer has the agent, model/effort and mode pickers under the field. Enter sends, Shift+Enter starts a new line, and prompts can be queued while the agent works.
- After a turn it lists the files changed, with Review Code (a diff tab).
- Agent questions are interactive forms.
- Its FAQ: **a Claude subscription can't authorize its Claude Agent chat**. That needs an API key or JetBrains AI. A subscription runs Claude Code in a terminal tab instead.

## Decisions (the maintainer's answers)

1. **Integration: ACP through an adapter.** OxIDE gets a pure-Rust ACP client (`oxide-acp`, a platform crate like `oxide-lsp`: JSON-RPC over the agent's stdio, a reader and writer thread, events to the UI thread). Claude Code connects through its ACP adapter (`@agentclientprotocol/claude-agent-acp`, a Node package run out of process, as rust-analyzer is). Other ACP agents (Gemini CLI, Codex, …) then need only a contribution. Rejected:
   - driving the `claude` CLI's own stream-JSON directly: Claude-only, so each agent would need its own integration;
   - running both behind a trait: more work up front.
2. **Permissions: a mode picker and inline approvals.** The agent's modes (from ACP's session modes; Claude Code's are Default/Ask, Accept Edits, Plan, Bypass) in a picker under the composer. When the agent asks (`session/request_permission`), the chat shows a card with its options (Allow, Allow Always, Reject…) inline.
3. **Edits: applied, with a reviewable diff.** The agent writes through the client (`fs/write_text_file`): an open file changes in its editor (an undoable edit; autosave writes it); others are written to disk. Local History records the file before the write (Undo). The chat shows each edit's diff compactly, with **Review** (OxIDE's diff viewer) and **Undo**.
4. **Sessions: per project, in OxIDE's data folder.** A session list per project (keyed by the project's path) lives under OxIDE's data directory, never in the project. It holds each session's agent, title (its first prompt), times and the agent's own session id; resuming uses ACP's `session/load` when the agent supports it.

## Shape

- **`oxide-acp`** (platform): the protocol client. It names no agent; the boundary test forbids "claude" in platform crates.
- **Agents as contributions:** `oxide_workbench::agent::AgentContribution` (a name, an icon, the command that starts it, its environment). `oxide-agent-claude` contributes Claude Code. It prefers an installed `claude-agent-acp`, else runs `npx -y @agentclientprotocol/claude-agent-acp`.
- **The workbench's `agents` module:**
  - the **Agents** tool window on the right: the configured agents, whether each can start, the project's sessions (newest first), and New Session;
  - the session's **chat tab** in the editor area: a transcript (Markdown messages via `DocPopup::embedded`, thoughts, tool calls with their status, diffs, permission cards, the plan) over a composer (a multi-line field, Enter sends, Shift+Enter a new line), with the mode picker and Stop.

## Since (D-261)

- **More agents:** Codex (`@zed-industries/codex-acp`), Gemini CLI (`--acp`) and OpenCode (`opencode acp`) as contributions, off by default, and a custom agent (any ACP command) from Settings ▸ Tools ▸ AI Agents, which turns each on or off. Only Claude Code was tried live.
- **The chat:** a prompt queue, attachments (files and selections, sent as ACP resources), the context used, slash commands, the session's changes with Review and Undo All, and Rename/Delete for sessions (Delete also asks the agent to delete it, when it can).
- **The log, as OpenIDEA's (D-264):** steps fold into summary lines and finished turns into one line between your message and the answer; shimmering text while working; references and artifacts; context, 5-hour and weekly limit meters (the Claude adapter passes the CLI's `rate_limit_event` in `usage_update._meta`, read by `oxide-agent-claude`), time worked; a Changes sidebar.
- **Message actions and more (D-265):** Copy, Quote Reply, Edit, Run Again, Fork (`session/fork`, whole sessions: the adapter's cursors for forking at a message come only over ACP v2); commands' output and exit codes through the terminal extension (`clientCapabilities._meta.terminal_output`); `/context` and `/compact` from the context meter.
- **Worktrees (D-267, the maintainer's choice):** a session can work in a git worktree of its own instead of the project (chosen per session, Local by default); its changes come from git and are accepted into your checkout.
- **Edits reported in part:** Claude Code's Edit tool reports only the strings it swapped, not the whole file. Undo and Review handle both (`agents::revert`).

## Risks and open questions

- **Authentication (checked live, 2026-11-24).** The adapter (`@agentclientprotocol/claude-agent-acp` 0.110.1 via `npx`) runs Anthropic's Claude Agent SDK on the user's existing Claude Code login. On the maintainer's machine it reported itself authenticated with their Claude Max subscription and offered no `authMethods`; no API key was needed. Its `initialize` also said it loads sessions (`loadSession`) and lists, resumes, closes and deletes them. Its `session/new`:
  - took about 2.5 s;
  - gave the modes Manual (`default`), Accept edits, Plan, Auto (the current one) and Bypass permissions;
  - gave a `model` setting (`configOptions`, category `model`): Opus 5.5 current, with Fable, Sonnet, Haiku and older models.
- **Node.** The adapter needs Node (`npx`). OxIDE itself stays pure Rust; the agent is an external tool like rust-analyzer.
- **Protocol churn.** ACP is young; the client keeps to the documented methods and ignores unknown updates.
