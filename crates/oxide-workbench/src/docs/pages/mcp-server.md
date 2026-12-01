---
id: mcp-server
title: The IDE's MCP server
group: Agents
order: 71
summary: OxIDE's tools for coding agents (problems, symbols, rename, reformat, build, call hierarchy, run configurations, the Terminal, files, search and git), inside OxIDE and for MCP clients outside it, with Auto-Configure and brave mode.
---
OxIDE offers its own tools to coding agents through the Model Context Protocol (MCP), so an agent can check its work with what the IDE knows instead of guessing: the problems the editor shows, the declarations of symbols, a rename that reaches every reference, the project's build. The tools have the names IntelliJ's MCP server gives them, so agents that know those know these.

## The tools

| Tool | What it does |
|---|---|
| `get_file_problems`, `lint_files` | A file's errors and warnings from its language server, as the editor and the [Problems window](doc:problems) show them, with each one's line, column and the line's text. A file that isn't open is opened out of sight so its server analyses it. |
| `build_project` | Builds the project as **Build ▸ Build Project** ({{action:build.buildProject}}) does, and answers with whether it worked and the compiler's errors and warnings. |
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
| `read_file`, `create_new_file`, `replace_text_in_file`, `apply_patch` | Reading and changing files as the editor has them. Every change goes through your open editors, and [Local History](doc:local-history) keeps what each file was. Only files in the project can be changed. |
| `get_repositories`, `git_status` | The project's repository, its branch and remotes, and the files changed. |

The Preview and Documentation tools are there too: see [Coding agents](doc:coding-agents) and [Ask your agent about OxIDE](doc:agents-and-docs).

Long calls (a build, a run, a server still starting) answer when they're done or when their time is up; a run that's still going when time is up carries on in its window.

### Running things: brave mode

Before an agent runs a command in the Terminal or a run configuration, OxIDE asks: **Run on the Agent's Behalf?**, with what it would run, **Run** or **Cancel**. Tick **Don't ask again** in that dialog, or turn on **Run shell commands and run configurations without confirmation (brave mode)** in **Settings ▸ Tools ▸ MCP Server**, to let agents run things without asking.

## Agents inside OxIDE

A session started in OxIDE gets the tools through its own server, `oxide`, without any setup. An agent that can't take a server over its connection gets it as a program instead (`oxide mcp`) while the MCP server below is on.

## MCP clients outside OxIDE

Coding agents' command-line tools, or any other MCP client on your computer, can use the tools while OxIDE runs. Open **Settings ▸ Tools ▸ MCP Server** ({{action:ide.settings}}):

- **Enable MCP Server** starts the server (OxIDE asks you to confirm first). It listens on this computer only, at `http://127.0.0.1:<port>/mcp` (MCP's Streamable HTTP transport), and only clients that send its token are answered. **Port** is the port it tries first; if it's taken, the next free one is used.
- **Clients Auto-Configuration** lists the clients OxIDE knows, whether each is installed and configured. **Auto-Configure** adds the IDE's server to the client's own settings as `oxide-ide`, keeping everything else in the file; **Remove** takes it out again. Restart the client afterwards.
- **Manual Client Configuration**: **Copy Stdio Config** copies the JSON that runs `oxide mcp` (for any client that starts MCP servers as programs), and **Copy HTTP Stream Config** the server's address with its token, for clients that connect to a URL. Keep the token to yourself.

`oxide mcp` connects to the OxIDE that's running and passes everything through; a client started in a project folder gets that project's window, if it's open. Otherwise each tool takes `projectPath`, and a call without one goes to the window you used last. When OxIDE isn't running (or the server is off), `oxide mcp` serves only the documentation.

When a client that isn't configured starts in the Terminal, a banner at the top of the Terminal offers **Configure**, **Not Now** or **Don't Ask Again** (also **Suggest configuring a client that starts in the Terminal** on the settings page).
