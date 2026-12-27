---
id: coding-agents
title: Coding agents
group: Agents
order: 70
summary: Working with a coding agent inside OxIDE: sessions and the chat, attaching files, folders, commits, pictures and skills, permissions, questions and plans, reviewing changes with notes for the agent, undoing them, worktrees, MCP servers for agents, the agent registry, and the IDE's tools for agents.
---
OxIDE runs **coding agents** (AI assistants that read and change your code) inside the IDE. Each conversation is a **session** that opens as a chat tab in the editor area. The agent works in your project: it reads files, edits them, runs commands and asks you when it needs permission or a decision. You see every step in the chat, and you can review or undo its changes.

OxIDE talks to agents over the Agent Client Protocol (ACP), so any agent that speaks ACP can work here: those that come with OxIDE, and one of your own.

## Turn an agent on

Open **Settings ▸ Tools ▸ AI Agents** ({{action:ide.settings}}, or **Settings** at the bottom of the Agent Sessions window):

| Setting | What it does |
|---|---|
| **Enable …** | One switch per agent. Only agents that are on are offered. |
| **Encourage agents to ask questions** | Asks agents to put decisions that are yours to make (unclear requests, real trade-offs) to you as questions you answer in a card. On by default; applies to sessions started afterwards. |
| **Custom agent's name** and **Custom agent's command** | Your own agent: any program that speaks ACP, with its arguments (quotes group words). Turn it on with **Enable Custom agent**. |

OxIDE looks for an agent's program on your PATH and in the usual places programs are installed. Some agents that aren't installed can be fetched and run on demand through a package runner instead. If an agent can't start, its entry in the agent menu says why, for example that a program it needs isn't installed.

The Agent Sessions window is shown only while at least one agent is on.

## Signing in and API keys

An agent signs in its own way the first time it's used: through its command line, a browser or an account. When an agent says it needs a sign-in before it can work, the session says so and OxIDE asks how to sign in, with the ways the agent offers; choose one and the session goes on once it's done.

For agents that can use an API key instead, each agent's group on the AI Agents page has:

| Setting | What it does |
|---|---|
| **Sign in with** | **The agent's own sign-in**, or **An API key**, which OxIDE gives the agent when it starts (as the variable the agent reads, named in the setting's help). |
| **Set API Key…** | Type the key (hidden as you type). It's kept in your system's keychain, never in OxIDE's settings, and the agent starts again with it. |
| **Test Connection** | Starts the agent if it isn't running and says whether it answered: its name and version, and the ways it signs in. |

## Start a session

- {{action:agents.newSession}} starts a session with the first agent that can start, and opens the Agent Sessions window.
- In the **Agent Sessions** tool window (at the right; {{action:toolwindow.agents}}), click **New Session** (the first agent that's on). Its ▾ opens a menu: a new session with each agent that's on, in the chat or in its terminal, a session for each of your presets, **Ask Agent…**, **Save Session as Preset…** and **Configure Agents…** (the AI Agents settings). A new session opens in a tab of its own with its prompt focused, so you can type at once. Your sessions are listed under it, newest first.
- {{action:agents.ask}} (also in that menu) asks what the agent should do in a box over the window; Return starts a session with the first agent that can start and sends it what you typed. It has no keys to start with, because ⌃⌃ is Run Anything's, as in IntelliJ: give it some in **Settings ▸ Keymap** if you like (⌃⌃ included).

### Sessions in the agent's own terminal interface

Agents that have a command-line interface of their own can run a session there instead of the chat: choose **New … Session in Terminal** in the Agent Sessions window's **New Session ▾**. It opens a [Terminal](doc:terminal) tab running the agent's program in the project's folder, and the session is listed in the Agent Sessions window like any other, titled **… in Terminal #N**. Double-click it to go back to its tab; if the tab has been closed, it opens again with the agent continuing its last session, where the agent can. Its changes are the files it writes on disk: when it starts, OxIDE puts a label in [Local History](doc:local-history), and the session's menu has **Show Changes in Local History**, which shows the project's history with that label in it. (The chat's Review and Undo work on a chat session's own edits, which a terminal session doesn't report.) The program must be installed; the menu says when it isn't.

### Presets

A preset is a saved setup for new sessions: an agent, its mode, and its options as the agent offers them (the model, reasoning effort and so on). To make one, set a session up as you like it, then choose **Save Session as Preset…** in the Agent Sessions window's **New Session ▾** and name it. Your presets are listed in that menu; choosing one starts a session with that agent and, once the agent has opened it, sets its mode and options (any the agent no longer offers are left as they are).

Presets are kept in **Settings ▸ Tools ▸ AI Agents ▸ Presets**, a line each, where you can edit, reorder or delete them: `Name: agent=my-agent; mode=plan; model=fast; effort=high`, with the agent's id and the mode's and options' ids as the agent names them.

A new session opens as a chat tab in the editor area. The tab is titled after the session, with the agent's icon, and spins while the agent works.

## The Agent Sessions window

The window lists your sessions in every project, newest first: this project's at the top, then each recent project's that has any, under the project's name and folder. A project shows its initials on its color, as the project picker in the title bar does. Each session shows its agent's icon and how long ago it was used (such as "2m" or "4w"). Double-click a session to open it again: its conversation is loaded back from the agent, with a placeholder showing while it loads. Any project's session opens in this window, so you can follow sessions in several projects from one place. A session already open in another OxIDE window is shown there instead, and that window comes to the front.

Under each session are the files it changed, colored by what happened to them (added, modified or deleted), with the lines added and removed. Double-click a file of an open session to see its diff in the session's review; a closed session's file opens in the editor. A session in a worktree lists what git says changed there.

Right-click a session for **Rename…** and **Delete…** (deleting asks first), and **Generate Summary** (see [Summaries and commit messages](#summaries-and-commit-messages)); this project's sessions also have **Generate Commit Message**. Another project's session has **Open** (in this window) and **Open in** its project, which opens that project's window (opening the project if it isn't open, where **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Open project in** says).

To clear out old sessions, select several and delete them together: ⌘-click adds or removes one, and ⇧-click (or ⇧↑ and ⇧↓) selects everything from the last one you clicked. Then press ⌫, or right-click the selection and choose **Delete … Sessions…**. They can be from different projects. OxIDE asks once for all of them, and says if any [worktrees](#sessions-in-a-worktree) go with them; project and file rows in the selection are left alone.

Right-click a project to start a session there: **New *agent* Session** for each agent that's on. This project's also has **New *agent* Session in Terminal**, for agents with an interface of their own. Another project's session starts in this window, working in that project (see [Another project's session in this window](#another-projects-session-in-this-window)); that project's menu also has **Open Project**, which opens its window.

![The Agent Sessions tool window: New Session, and the sessions of this project](screenshot:agent-sessions)

An open session's icon shows what it's doing, whichever window it's open in: a spinner in its place while the agent starts, loads or works on it, and an orange dot on its corner while it waits for you to answer a question, review a plan or allow something. Rest the pointer on the icon to read the state (**Starting**, **Working** or **Needs input**). Its tab says the same: a spinner while the agent works, and an orange dot in its place while it needs you.

While a session is open, its subagents (helper agents it launched) are listed under it, each with its kind and what it was asked, and its state on its icon: a spinner while it runs, a red error icon if it failed, and a check once it's done. A subagent that launched its own has them under it. Double-click a subagent, or select it and press Enter, to open it in a tab of its own: what it was asked, its messages and steps, then its report once it's done. The tab follows the subagent while it works. It's for reading: you can't send a subagent a message. Subagents aren't listed for sessions that aren't open.

Sessions are remembered for the project in OxIDE's own state, never in the project folder.

### Another project's session in this window

A session of another project opened or started here works in its own project, as it would in that project's window:

- Its agent runs in that project's folder, and may read and write files only there. Its header shows that project and its branch, and its files are named from that project's folder.
- It's remembered with that project's sessions, so its project's window lists it too, with its state while it's open here.
- The IDE's own tools for agents (see [The IDE's own tools for agents](#the-ides-own-tools-for-agents)) work on this window's project, so the agent isn't offered them. Settings a project gives its agents (such as a build folder) aren't applied either.
- It works in the project's folder: worktree sessions are started from the project's own window.
- **Generate Commit Message** is left out: its changes are committed from its own project's window.
- `@` lists the project's files open in editors.

## Chatting with an agent

Type in the box at the bottom of the chat (the **composer**) and press Enter to send; Shift-Enter starts a new line. The box grows with your text.

- **While the agent works**, Enter queues your message instead: queued messages wait above the composer and are sent one at a time when the agent is done. Each has buttons to **Edit** it (back into the box), **Interrupt** (stop the agent and send this one now) and **Remove** it.
- **Stop** (■ beside the send button) stops the agent's current turn.
- **Slash commands:** type `/` to see the agent's commands, with hints. Use the arrow keys to choose, Enter or Tab to insert one, and Escape to close the list.
- **Mode and model:** the dropdowns inside the box choose the agent's model and its permission mode. A padlock shows modes that ask before acting.
- **Meters** under the box show how much of the context is used, any account limits the agent reports (with when they reset), cost and time worked. Click the context meter for **Show Context Usage** and **Compact Session**.

The chat shows your messages at the right and the agent's replies, thoughts and work as they stream in. Steps in a row fold into one line, such as "Edited 2 files · Ran 3 commands · Read 4 files +12 −3"; click it to see each step. A command shows its exit code and opens to its output. A finished turn folds its work away unless something failed or is waiting for you. Work done by an agent's helper agents (subagents) appears under the step that launched them: click it to follow a subagent's messages, thoughts and steps as it works, then read its report. A subagent working in the background shows as running until it reports back, even after the step that launched it has finished.

An agent can also start a turn on its own, without a message from you: when something it is watching fires (a monitor) or a background task reports back. The chat then shows a line, "The agent resumed on its own", followed by the agent's work, and the session counts as working until the turn ends. Once it ends, the line says why the agent resumed, if the agent reported a reason. **Stop** ends such a turn. If you send a message while it is still running, that turn ends and your message starts a new one.

The latest reply has **Copy**, **Quote Reply** and **Fork**. Right-click any message for **Copy** and, for your own, **Edit** and **Run Again**, or for the agent's, **Quote Reply**; **Fork Session** opens a new tab with a copy of the conversation so far. While you're scrolled up, **Jump to Latest** takes you back to the end.

To copy part of a message, select it: drag across the text, double-click a word or triple-click a paragraph, or press {{keys:selectAll}} to select the whole message, then press {{keys:copy}}. The chat holds one selection at a time, so selecting in another message clears the last one. Your selection stays while the agent keeps working.

Links the agent mentions, such as issues, pull requests, commits, websites and documents, appear as pills above the composer; each is a menu to open, copy or add it to your message.

While the agent watches commands in the background (a monitor, which wakes it when the command prints something), a **Monitors** pill says how many are at work. Its menu lists each by what it watches for, with its command, **Copy Command** and **Add to Message**. A monitor leaves the list when the agent stops it, when it times out, or when the agent stops. Agents report when a monitor starts and when it's stopped, not when its command ends on its own, so one whose command has finished stays listed until it times out.

You can also click a link in a message or a plan. A web address opens in your browser. An address the agent writes out in its text without making it a link works too, if it starts with `http://` or `https://`; addresses in code don't. A link to a file opens it in an editor, at the line the link names (`src/main.rs:12`, `src/main.rs#L12`), and a link to a folder shows the folder in your file manager.

## Adding files and selections to the chat

- **From the editor:** select some code, right-click and choose **Add to Agent Chat** ({{action:agents.addToChat}}). It attaches the selection, or the whole file if nothing is selected, to the last chat you used, starting a session if none is open.
- **`@` in the composer:** type `@` to look up a file (open files first, then the project's) and attach it.
- **The + button:**
  - **Reference a File** (the same as typing `@`);
  - **Folder…** attaches a folder: a link to it and its files, a few levels down;
  - **Commit…** lists the recent commits; the one you choose goes with its message and changes;
  - **Screenshot of the IDE** attaches a picture of OxIDE's window as it is, as an image;
  - **Skills…** lists the agent's skills (its own skills folders: yours and the project's); the one you choose tells the agent to use it;
  - **Attach Image…** opens a file picker for images and videos;
  - **MCP Servers…** opens the agents' MCP servers (below).
- **Drag and drop** files from the Finder onto a chat, or paste files or an image.

Attachments show as chips above your text; click a chip's ✕ to remove it.

Once sent, attachments show above your message: pictures and videos as thumbnails (a video by a frame from it, with a play mark), and the others by name. Click a thumbnail to open the session's gallery at it: the picture or video shown large over the window, fitted to it. Sessions you reopen show their pictures the same way, as long as the files are still there.

In the gallery:

- **{{keys:moveLeft}}** and **{{keys:moveRight}}**, or the buttons at its sides, go to the previous and next picture or video in the session, oldest first; the top bar says which one it is ("3 of 7").
- A video plays as it opens: click it, or press **Space**, to pause and play it, and drag the bar under it to move through it.
- The buttons at the top right open the file in an editor tab (a picture), in your system's app for it, or show it in the Finder.
- **Escape**, the close button or a click outside the picture closes it, and the picture goes back to its thumbnail in the chat.

The agent can show you pictures and videos too, such as a screenshot or screen recording of the app it changed: they show as thumbnails on its side of the chat, where it showed them, and open the same way. It shows them with the IDE's `show_media` tool (below), or by sending a picture in its message. They stay in sight when the turn's work folds into one line.

## Permission requests

When the agent wants to do something its mode doesn't allow on its own, such as running a command or editing a file, the chat shows a card, "Allow …?", with the agent's options (for example allowing it once, always, or rejecting it). Click one to answer; the chat keeps a line saying what you chose. If you stop the turn, unanswered requests are canceled.

Choose a mode that asks less often, or more, from the mode dropdown in the composer.

## Questions from the agent

An agent can ask you questions as a form. The oldest waiting question appears as a card above the composer: its options as cards (one may be marked **Recommended**), each with a number key that picks it, and **Other** to type your own answer. Several questions show as tabs. **Submit** sends your answers once every question has one (Enter submits), and **Skip** (or Escape) lets the agent carry on without an answer. The chat keeps a line with what you answered.

## Reviewing a plan

In a planning mode, the agent ends by showing you its plan in a card, as a document, with its question. You can:

- **Accept** it (or accept and switch to a mode that asks less, when the agent offers that), and the agent starts work;
- **Request changes**: type what you'd like changed and press Enter (**Send changes**). The agent keeps planning with your notes.

The agent's to-do list for its work, when it reports one, shows in the chat as a **Plan** card with each step's status.

## Reviewing and undoing changes

Every edit the agent makes is a line of its own in the chat, such as "Edited main.rs src" or "Created health.rs src", with the lines added and removed. Click it to open its diff, with **Review** (open it in a diff tab) and **Undo**. OxIDE writes the agent's edits through your open editors, and Local History keeps what each file was before.

Each turn that changed files ends with a list of them: "3 files changed +40 −3", with **Review** and **Undo** for the turn's changes, then each file with what was added and removed. Click a file to see its diff. Long lists show five files and **Show N more**.

Once there are changes, the chat's header shows **Review Code** with the lines added and removed. Click it to open the **Changes** sidebar at the chat's right; its ▾ has **Review Code** (a diff tab per file) and **Undo All Changes**.

The Changes sidebar lists each changed file, colored by what happened to it, with its lines added and removed:

- **Whole Session** or **Last Turn** chooses which changes to list.
- Double-click a file to see its diff; right-click it for **Show Diff**, **Open File** and **Rollback…**.
- **Refresh**, **Rollback All Changes…** and **Hide Changes** are in the sidebar's title row.

Undo only reverses an edit where it can find the agent's text unchanged; if the file has changed since, it says so and leaves it alone.

## Summaries and commit messages

An agent can summarize a session or write a commit message for its changes, without adding anything to your conversation: OxIDE asks a hidden copy of the session (a fork), so the agent knows what was done and why, then throws the copy away. An agent that can't fork a session is given the session's changes and conversation in a new hidden session instead.

- **Generate Summary** (a session's menu in Agent Sessions, or the ▾ beside **Review Code**) adds a **Summary** card to the end of the chat, with **Copy**. The summary is remembered with the session.
- **Generate Commit Message** (the same menus) shows the **Commit** tool window with the message filled in and the session's files ticked.
- In the **Commit** tool window, **Generate Commit Message with an Agent** (the sparkle beside the gear) asks your default agent to describe the ticked changes. See [Writing the commit message](doc:git#writing-the-commit-message).

While it writes, the session's tab shows nothing new; a note says when the summary or message is ready, or why it couldn't be written.

### Notes for the agent

A diff opened from the chat (**Review Code**, a file's **Review**, or the Changes sidebar) is a review: you can leave the agent notes on its code, asking it to explain something or saying what to change, and send them all with your next prompt.

- **Click a line number** on the right (the agent's version) to add a note on that line, or on the selected lines if the selection takes it in. **Add Note** in the diff's toolbar does the same for the caret's line or the selection.
- Type the note and click **Add Note**. A note shows as an icon by its line; rest the pointer on it to read it, and click it (or its line number) to edit or delete it.
- **Finish & Attach Notes** (with how many there are) attaches every note to the chat, each with the code it's on, and puts you in its prompt. Write anything else you want to say and send: the agent gets the notes with your message. Review its next changes the same way.

## MCP servers for agents

**Settings ▸ Tools ▸ AI Agents ▸ MCP Servers** gives agents more tools and data sources: MCP servers you add there are passed to every session you start afterwards. **Global** servers are for every project; **This Project**'s are kept with the project (one with a global server's name replaces it there).

**Add…** opens the configuration as JSON, in the form desktop AI apps use: `mcpServers`, each server by name, with a `command` (and `args`, `env`) or a `url` (and `headers`; `"type": "sse"` for an SSE server). Paste several at once if you like. Each server has a switch to turn it off without removing it, **Edit…** and **Remove**. Every agent runs servers that are programs; an agent gets servers at a URL only if it says it can reach them.

## Agent registry

**Settings ▸ Tools ▸ AI Agents ▸ Agent Registry** lists the agents in the [ACP registry](https://agentclientprotocol.com) (or your organization's: set **Registry** to its address), with what each is, its version, who makes it and how it's distributed. **Install** downloads it into OxIDE's data folder, over HTTPS only: an archive (zip or tar) or a program for your computer, checked against its published checksum, or a package installed with its package manager. When the registry gives no checksum for a download, the card says so and **Install** asks first, since OxIDE can't check the file. An installed agent appears with the others: in the agent menu, and with its own switch on the AI Agents page. When the registry has a newer version, **Update to …** installs it, and its next session uses it; **Remove** deletes it. **Refresh** reads the registry again.

## Sessions in a worktree

In a git repository, a new session can work in a **worktree** of its own instead of your checkout. Above the prompt of a new session (before its first message), choose **New Worktree** instead of **Local**. OxIDE makes a git worktree on a new branch (`oxide/agent-…`) from your current commit, kept in OxIDE's state folder, not in your project. The agent works there, so it can't touch your working copy, and several sessions can work at once. The chat's header shows the worktree's branch. You can choose this from your phone too, when you [start a session there](doc:mobile-devices#start-a-session-from-your-phone).

To give the worktree a name of your own, click the pencil beside **New Worktree** (**Rename Worktree…**) before you send the first message, and type a branch name. The branch is renamed and the worktree's folder with it (`oxide/fix-login` is in `fix-login`). The mode and model you chose stay as they are.

For a worktree session, the Changes sidebar comes from git: **Uncommitted** and **Committed** changes (each commit with its files), compared with where the worktree started, including changes made by commands. Rollback returns a file (or everything) to the start. **Accept** (✓) copies every changed file into your checkout, through Local History; files you've changed in your checkout since the worktree started are left as they are, and OxIDE tells you which.

Deleting the session removes its worktree and branch, with any changes left in them, unless another session works there too.

If a session's folder is deleted, moved or can't be read, the chat says so and stops there: other sessions carry on. Your next message is kept in the queue. Put the folder back and send a message to go on, or start a new session. It's the same when an agent stops or can't open a session: OxIDE tries again when you send a message, not by itself.

## Alert sounds

OxIDE can play a sound when an agent finishes its queue or needs you: choose sounds for **AI agent finished its queue**, **AI agent asks for permission**, **AI agent's plan is ready for review** and **AI agent asks a question** in **Settings ▸ Appearance & Behavior ▸ Sounds** (the plan and question ones play the permission sound until you choose their own), and turn on **Only while OxIDE is in the background** if you only want them when you're elsewhere.

## The IDE's own tools for agents

OxIDE gives agents that support MCP servers its own server, named `oxide`, with tools for the IDE. Nothing needs setting up: it's offered to each session automatically.

- **Code intelligence, running, files, search and git:** problems, builds, symbols, call hierarchy, rename, reformat, run configurations, Terminal commands and more. See [The IDE's MCP server](doc:mcp-server), which also covers giving the same tools to agents running outside OxIDE.

- **Preview tools** drive the [Preview tool window](doc:live-preview): list a file's previews, show one and wait for its build (with the build's errors if it fails), choose the device and light or dark appearance, rebuild it, and say what's showing. You see the preview update as the agent works.
- **Show pictures and videos:** `show_media` shows you pictures and videos from your computer in the chat (and on your phone), so an agent can show you the result of its work rather than describe it. It only shows them: nothing is sent to the agent. Agents in a session have it; clients of the IDE's MCP server outside OxIDE don't, as they have no chat to show them in.
- **Documentation tools** let agents running inside OxIDE read this documentation, so you can ask an agent how to do something in OxIDE. See [Ask your agent about OxIDE](doc:agents-and-docs).
