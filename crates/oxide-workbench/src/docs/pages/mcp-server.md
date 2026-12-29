---
id: mcp-server
title: The IDE's MCP server
group: Agents
order: 71
summary: OxIDE's tools for coding agents (problems, symbols, rename, reformat, build, call hierarchy, run configurations, the Terminal, files, search, version control and pull requests), inside OxIDE and for MCP clients outside it, with Auto-Configure and brave mode.
---
OxIDE offers its own tools to coding agents through the Model Context Protocol (MCP), so an agent can check its work with what the IDE knows instead of guessing: the problems the editor shows, the declarations of symbols, a rename that reaches every reference, the project's build. The tools have the names IntelliJ's MCP server gives them, so agents that know those know these.

## The tools

Each tool's parameters, what it answers, and whether it asks you first are in the [MCP tools reference](doc:reference-mcp-tools).

| Tool | What it does |
|---|---|
| `get_file_problems`, `lint_files` | A file's errors and warnings from its language server, as the editor and the [Problems window](doc:problems) show them, with each one's line, column and the line's text. A file that isn't open is opened out of sight so its server analyzes it. |
| `build_project` | Builds the project as **Build ▸ Build Project** ({{action:build.buildProject}}) does, and answers with whether it worked and the compiler's errors and warnings. You're asked first (see below). |
| `get_symbol_info` | The documentation of the symbol at a line and column (Quick Documentation) and where it's declared. |
| `search_symbol` | Finds declarations by name across the project and its libraries, as Go to Symbol does. |
| `analyze_calls` | A function's callers or callees, a few levels deep (the [Call Hierarchy](doc:navigation)). |
| `rename_refactoring` | Renames a symbol and every reference to it, as **Refactor ▸ Rename** does, and saves the files. |
| `reformat_file`, `optimize_imports` | Reformat a file, or optimize its imports, as the Code menu does, and save it. |
| `get_project_modules`, `get_project_dependencies` | The project's modules (its packages and their targets, as the build tool sees them) and its resolved dependencies. |
| `get_run_configurations` | The [run configurations](doc:run-configurations), and a file's run points (its gutter's ▶). |
| `execute_run_configuration` | Runs a configuration (or a file's run point) in the Run window, waits for it to end and answers with its exit code and output. Arguments, environment variables and the folder can be changed for that run only. |
| `execute_terminal_command` | Runs a shell command in a tab of the [Terminal](doc:terminal), in the project's folder, and answers with its exit code and output. |
| `get_all_open_file_paths`, `open_file_in_editor` | What's open in the editor; opening a file at a line. |
| `list_directory_tree`, `search_file`, `search_text`, `search_regex` | The project's files as a tree, and searches through Find in Files' index, including text you haven't saved. |
| `read_file`, `create_new_file`, `replace_text_in_file`, `apply_patch` | Reading and changing files as the editor has them. Every change goes through your open editors, and [Local History](doc:local-history) keeps what each file was. `apply_patch` checks the whole patch first: if any part doesn't fit, nothing is changed. It deletes only files (never a folder), to the Trash. |
| `get_repositories`, `git_status` | Which version control system the project is in, its repositories, their branches and remotes, the current change in a system that has one, any other system the same folder is in, and which of the tools below work in each; the files changed, and what's staged. |
| `vcs_log`, `vcs_show_commit`, `vcs_diff`, `vcs_file_at_revision`, `vcs_annotate` | The history: commits (by branch, file, message, author or date), one commit's changes, the differences between revisions or with the files on disk, a file as it was, and who last changed each line. |
| `vcs_branches`, `vcs_conflicts`, `vcs_locks`, `vcs_operations`, `vcs_stashes`, `vcs_worktrees` | The branches and tags, a stopped merge's conflicts and each side's version, the files locked and by whom, what was done to the repository, the changes put aside, and the worktrees. |
| `vcs_fetch` | Asks the server for new commits and branches. Your files and branches stay as they are. |
| `vcs_commit`, `vcs_stage`, `vcs_rollback` | Commits files (or what's staged), or changes the last commit; stages and unstages; puts files back as they were. You're asked first, for these and all those below. |
| `vcs_update`, `vcs_checkout`, `vcs_branch`, `vcs_tag`, `vcs_remote` | Update from the server, switch branches, and create, rename and delete branches, tags and remotes. |
| `vcs_merge`, `vcs_rebase`, `vcs_apply_commits`, `vcs_rewrite_commits`, `vcs_reset` | Merge, rebase, cherry-pick and revert; reword, squash and drop commits; move the branch to another commit. |
| `vcs_resolve_conflict`, `vcs_operation` | Settle conflicts, then go on with the stopped operation, or give it up. |
| `vcs_change` | In a system whose files are always part of a current change: describes it, starts a new one, or squashes it into the one before. |
| `vcs_lock`, `vcs_undo`, `vcs_stash`, `vcs_worktree`, `vcs_init` | Lock and unlock files; take back an operation; put changes aside and take them back; add and remove worktrees; make the project's folder a repository. |
| `push_branch` | Pushes a branch (the current one unless another is named) as **Git ▸ Push** does: to its upstream, or to `origin` under its own name, setting the upstream. It never forces: if the remote branch has commits yours hasn't, it's refused and nothing is asked. You're asked first (see below). |
| `create_pull_request` | Creates a pull request on GitHub, as **Create Pull Request** in the [Pull Requests window](doc:git#pull-requests) does, with the GitHub account you've logged in to OxIDE with (**Git ▸ Manage GitHub Accounts…**). It proposes a branch (the current one unless another is named) for the repository's default branch, or the base it's given, with the title, description and draft setting the agent gives. If the remote doesn't have all of the branch, it's pushed first. A branch that already has an open pull request is told which one, and nothing is created. You're asked first. |
| `list_pull_requests` | The repository's pull requests on GitHub (open, closed or all), most recently updated first, with each one's number, title, status, author, branch, base and page; or only those from one branch. |
| `xdebug_list_breakpoints`, `xdebug_add_breakpoint`, `xdebug_remove_breakpoint` | The [breakpoints](doc:debugger) in the editor's gutter: listed, added on a line (with a condition, or a message to log instead of stopping) and removed. |
| `xdebug_start_debug_session` | Debugs a run configuration and waits until the program stops at a breakpoint or ends, answering with where it stopped. You're asked first, as for a run. |
| `xdebug_get_state` | The session's state: running or stopped and why, the stopped thread's stack, and the selected frame's variables (another frame's when it's named). |
| `xdebug_evaluate`, `xdebug_control` | Evaluate an expression in the stopped program's frame, as Evaluate Expression does; resume, pause, step over, into or out, or stop, waiting until it stops again. Everything shows in the Debug window as it happens. |

### Choosing the tools clients see

The **Tools** section of **Settings ▸ Tools ▸ MCP Server** lists every tool with a switch. A tool switched off isn't offered to clients, and a client that calls it anyway is told it's turned off.

Every tool's description takes room in a client's context. **Router mode: list only the most used tools** lists just the tools agents reach for most (`get_file_problems`, `build_project`, `search_symbol`, `get_symbol_info`, `search_text`, `read_file`, `replace_text_in_file` and `rename_refactoring`) and two more: `find_tools`, which finds the others by what they do and answers with their descriptions, and `call_tool`, which calls one by name. Tools switched off stay hidden from `find_tools` too. The settings apply to OxIDE's own agents' clients and outside clients alike when you click Apply or OK; a client sees a changed list when it next asks for it (most do when they start).

### What the tools can reach

The tools read only the project's files, plus files you already have open in the editor (a library's source you went to, for example), and write only inside the project. A path outside it, or one that leads out of it through a symbolic link, is refused, and so are pipes, devices and files over 16 MB.

The Preview and Documentation tools are there too: see [Coding agents](doc:coding-agents) and [Ask your agent about OxIDE](doc:agents-and-docs).

Long calls (a build, a run, a server still starting) answer when they're done or when their time is up; a run that's still going when time is up carries on in its window.

### Running things: brave mode

Before an agent runs a command in the Terminal or a run configuration, debugs one, or builds the project, OxIDE asks **Run on the Agent's Behalf?** It shows everything that would run: the whole command, or the configuration's command line with any arguments, environment variables and folder the agent changed for this run. Every character is shown as it is: a run of spaces as **⟨N spaces⟩**, a tab as **⇥**, a line break as **⏎**, and control or invisible characters by their code (**⟨U+…⟩**), so nothing can be hidden off to the side. Long text wraps and scrolls. **Run** runs it; **Cancel**, which Return presses, doesn't.

After an agent writes a build file (a build script, the project's manifest, the build tool's settings), the next problems check that saves files asks too, because checking runs the build. **Don't Check** gives the problems found without it.

Before an agent pushes a branch or creates a pull request, OxIDE asks **Publish on the Agent's Behalf?** first. It shows exactly what would happen: the branch, the remote and branch it goes to (and whether that's new there, and whether the repository's `pre-push` hook runs), the commits pushed, and for a pull request the repository, the base, the title and the description. **Push** or **Create Pull Request** does just that; **Cancel**, which Return presses, does nothing.

Before an agent changes the repository in any other way (a commit, a checkout, a merge, a rollback), OxIDE asks **Change the Repository on the Agent's Behalf?** It shows what would change: the files, the commits by their ids and messages, the branch, and any changes that would be lost. If the repository changes while the question is open, so that the answer would do something else, nothing is done and the agent is told.

Not every system has every tool: only Git has stashes, for example, and it has no locks. An agent that calls a tool the project's system doesn't have is told so, and nothing is asked.

Tick **Don't ask again** in any of these dialogs, or turn on **Run shell commands and run configurations without confirmation (brave mode)** in **Settings ▸ Tools ▸ MCP Server**, to let agents run, build, change the repository, push and create pull requests without asking.

In a project open in [Safe Mode](doc:project-security#safe-mode), these tools, all the version control tools whose names start with `vcs_` (they run the system's program, with the repository's own settings and hooks) and pushing, and the ones that need a language server, a formatter, a preview or the build tool, wait until you trust the project.

## Agents inside OxIDE

A session started in OxIDE gets the tools through its own server, `oxide`, without any setup. An agent that can't take a server over its connection gets it as a program instead (`oxide mcp --session`) while the MCP server below is on. That program connects with a token OxIDE makes each time it starts and hands to the session when it starts it. The token is never saved to a file, and it isn't one of the client apps on the settings page: there's nothing to configure or revoke, and it stops working when you quit OxIDE.

## MCP clients outside OxIDE

Coding agents' command-line tools, or any other MCP client on your computer, can use the tools while OxIDE runs. Open **Settings ▸ Tools ▸ MCP Server** ({{action:ide.settings}}):

- **Enable MCP Server** starts the server (OxIDE asks you to confirm first). It listens on this computer only, at `http://127.0.0.1:<port>/mcp` (MCP's Streamable HTTP transport), and only clients that send a valid token are answered. **Port** is the port it tries first; if it's taken, the next free one is used.
- **Clients Auto-Configuration** lists the clients OxIDE knows, whether each is installed and configured, and for a configured one when it was set up and last used. **Auto-Configure** adds the IDE's server to the client's own settings as `oxide-ide`, keeping everything else in the file, and gives the client its own token (see below). Restart the client afterwards. Before OxIDE first changes a client's file, it keeps a copy beside it (named `….oxide-backup`). The file is written whole or not at all, and a file OxIDE can't read or understand is left alone.
- **Manual Client Configuration**: **Copy Stdio Config…** copies the JSON that runs `oxide mcp` (for any client that starts MCP servers as programs), and **Copy HTTP Stream Config…** the server's address with a token, for clients that connect to a URL. Each first asks which app the configuration is for: that app gets its own token and is listed below the buttons. Keep an HTTP configuration's token to yourself.

### Each app's own token

Every client app has its own token, so you can cut one off without affecting the others. The server knows which app is calling: the dialog asking before a run says so ("*app* wants to run…", naming the app).

- A configured client's settings name only the client (`oxide mcp --client <its id>`), never the token: `oxide mcp` reads that client's token from OxIDE's data folder, where it's readable only by you.
- **Revoke** makes a client's token stop working at once, even on a connection it has open. The client stays listed as revoked and can't connect until you **Regenerate** its token or configure it again.
- **Regenerate** gives the client a new token and makes the old one stop working. A client using `oxide mcp` picks it up by itself from its next message; for a client set up with Copy HTTP Stream Config, the new configuration is copied for you to give it.
- **Remove** takes the server out of an auto-configured client's settings and revokes its token; for a client set up by hand, it revokes the token and takes the client off the list.

`oxide mcp` connects to the OxIDE that's running and passes everything through; a client started in a project folder gets that project's window, if it's open. A client started in a folder that isn't in an open project is refused rather than sent to another project; it can name one with each tool's `projectPath`. A client that connects over HTTP without saying where it runs gets the project if only one is open, and otherwise must pass `projectPath`. When OxIDE isn't running (or the server is off), `oxide mcp` serves only the documentation.

When a client that isn't configured starts in the Terminal, a banner at the top of the Terminal offers **Configure**, **Not Now** or **Don't Ask Again** (also **Suggest configuring a client that starts in the Terminal** on the settings page).

### Clients set up before each app had its own token

Earlier versions of OxIDE gave every client one shared token. When OxIDE starts and finds that token, it moves each client it configured with it to a token of its own, rewriting that client's settings as **Auto-Configure** does (the copy of the file from before OxIDE first changed it is kept). Then the shared token stops working and is deleted. A notification says which clients were moved: restart them to reconnect.

If OxIDE can't move a client (its settings file can't be read or written), the notification names it. That client is listed as *Not connected: no token of its own*: click **Auto-Configure** beside it to connect it again. OxIDE can't find clients you set up by hand with the shared token (with **Copy Stdio Config…** or **Copy HTTP Stream Config…**). Copy their configuration again to connect them.
