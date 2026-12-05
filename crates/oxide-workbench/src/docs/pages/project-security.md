---
id: project-security
title: Project security and Safe Mode
group: Start
order: 4
summary: Why OxIDE asks whether to trust a project it hasn't opened before, what Safe Mode holds back, and how Trusted Locations skip the question.
---
Opening a project can run its code: a build tool's sync runs its build scripts and macros, a language server loads and builds the project, run configurations, tasks, version control and coding agents run programs it names. So the first time you open a project OxIDE doesn't know, it asks first, as IntelliJ does.

## Trust and Open Project?

The question has three answers:

- **Trust Project** opens it with everything on. OxIDE remembers the answer: the project opens trusted from then on.
- **Preview in Safe Mode** opens it to read, with none of its code run. See [Safe Mode](#safe-mode).
- **Don't Open** closes its window.

![Trust and Open Project? over a project opened in Safe Mode, with Don't Open, Preview in Safe Mode and Trust Project](screenshot:safe-mode-prompt)

**Trust all projects in '…' folder** trusts the folder the project is in, and every project in it, as a [trusted location](#trusted-locations).

A project you create with **New Project** is trusted. So is a Git worktree of a trusted repository (a coding agent's worktree, say): one Git made, whose repository's worktree list names it back. A `.git` file that only claims to be one isn't trusted.

## Safe Mode

In Safe Mode OxIDE is an editor: you can open, read, search and edit files, with their syntax colours, but it runs nothing of the project. The title bar says **Safe Mode**, and a banner over the editors says so too. Held back until you trust the project:

- the profiles: no sync, no build tool, no tool window of theirs, none of their checks;
- language servers, so no completion, errors, navigation or formatting from them;
- run configurations, tests, builds and debugging, with their steps before launch (opening a web browser, say); the configurations a project suggests aren't looked for either, as finding them runs its build tools;
- [external tools](doc:external-tools): they're yours, but they run in the project's folder on its files, so running one asks **Trust Project?** first, and it runs once you trust it;
- the profiles' settings, such as a toolchain's version and location, which run the toolchain the project chooses;
- version control, entirely (Git reads the repository's own settings, which may name programs);
- coding agents (they read the project's own settings and servers);
- links in a document's preview other than web pages and mail: a `file:` link could open the project's own app or script.
- the [IDE's tools](doc:mcp-server) that run something of the project for an agent or an MCP client: builds, runs, Terminal commands, the build tool's view of the project, and the tools that need a language server, a formatter or a preview. The call waits, and **Trust Project?** is asked; if you cancel, the agent is told the project isn't trusted.

Your own **Terminal** isn't held, as in IntelliJ (an agent's Terminal commands are, above): it's your shell, started in the project's folder, so what your shell's setup does there (direnv, a prompt that shows Git's status) still happens.

Running, building or debugging something, or anything of version control, asks **Trust Project?** first: **Trust Project** trusts it and then does what you asked; **Cancel** doesn't.

To trust the project at any time, click **Safe Mode** in the title bar, the banner's **Trust Project…**, or choose **Trust Project…** in Find Action ({{action:ide.findAction}}). Everything held back starts at once, without opening the project again.

## Trusted locations

Projects in a trusted location, and in folders inside it, open trusted, without the question. The locations are a list in **Settings ▸ Build, Execution, Deployment ▸ Trusted Locations**:

- **+** ({{keys:editor.generate}}) adds a folder, chosen in the system's folder panel. A folder under your home folder is shown as `~/…`.
- **−** (Delete) removes the selected folders. Their projects ask again the next time they open, unless you trusted them one by one.
- **Edit** (Enter, or a double-click) changes a folder in place, so you can type a path such as `~/Development`.

**Trust all projects in '…' folder**, in the question, adds the project's parent folder to the list.

See [Lists](doc:settings#lists) for the rest of what a list in Settings does.
