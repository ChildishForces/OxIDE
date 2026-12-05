---
id: run-configurations
title: Run configurations
group: Run and debug
order: 60
summary: Running your programs: the run widget in the title bar, the gutter's ▶ markers, run configurations and where they're stored, and the Run tool window.
---
A **run configuration** says what to run and how: a name, a type, the type's settings (such as a command and its arguments, or a program and its working directory) and environment variables. OxIDE works the way IntelliJ does: you pick a configuration in the title bar and run or debug it, or you click a ▶ in the editor's gutter and OxIDE makes a configuration for you.

## Run something quickly

- **From the gutter:** click the ▶ beside a program's entry point or a test, and choose **Run '…'** (or **Debug '…'**) from the menu that opens below it.
- **From the caret:** {{action:run.runContext}} runs the ▶ at or above the caret. The editor's context menu offers the same, as **Run '…'** and **Debug '…'**.
- **The selected configuration:** {{action:run.run}} runs the configuration selected in the title bar. If none is selected, it runs the ▶ at or above the caret.
- **Any configuration:** {{action:run.chooseRun}} opens a list of every configuration in the middle of the window; pick one to run it. {{action:run.chooseDebug}} does the same for debugging, and lists only configurations that can be debugged.

If there's nothing to run where the caret is, OxIDE says "Nothing to run here".

## Run Anything

Press Control twice (Control pressed and released on its own, then again), or choose {{action:ide.runAnything}}, to open **Run Anything**: one field to run whatever you need. As you type, the list keeps the rows that contain what you typed:

- completions of the line you're typing, when it starts with a tool's name: the tool's commands, then the options of the command typed, then the values an option takes (for example the project's programs after an option naming one);
- the command lines you ran from it before (marked "recent"), kept with the project between sessions;
- commands your languages' tools offer, and the project's own (its programs and tests);
- every run configuration;
- the projects you opened recently, to open one.

![Run Anything with a command's first word typed: the commands that match, to run](screenshot:run-anything)

Pick one with ↑↓ and Enter to run it, or Shift+Enter to debug it instead. To run a command line of your own, type it; when nothing in the list matches, Enter runs what you typed (the last row, **Run the command typed**, does too). A command line that starts with a tool's name runs as that tool's temporary configuration; any other runs as a **Program** configuration in the project's folder. Either way it's selected in the title bar and keeps its steps before launch. A tool's window may have a button that opens Run Anything with its name already typed.

All of these are also in the **Run** menu, next to **Edit Configurations…** and **Stop**.

## The run widget in the title bar

The right of the title bar holds the run widget:

- **The configuration chooser** shows the selected configuration's icon and name. Click it for a list of every configuration; choosing one selects it. When the selected configuration is temporary, the list also offers **Save '…' Configuration**. The last row is **Edit Configurations…**. The list shows ten configurations at a time; scroll it with the mouse wheel or trackpad, or type in the search field at the top to keep only the configurations whose name contains what you type (↑↓ and Enter still pick one). **Edit Configurations…** stays at the bottom, below the scrolling list. The **Run…** and **Debug…** lists work the same way.
- **Run, Debug and Stop from the list:** the selected row, and the row under the mouse, show **Run** and **Debug** buttons at their end (**Rerun** and **Stop** while that configuration is running or being debugged). Clicking one runs, debugs or stops that configuration and selects it. Hold ⌘ while clicking to keep the list open, so you can start several configurations one after another, as in JetBrains IDEs.
- **Where it runs:** some configuration types run in more than one place, for example on this computer or on a simulator. For those, a second chooser beside the name picks the destination.
- **Run** and **Debug** run or debug the selected configuration. Hover over a button to see what it does.
- **Stop** appears while something runs.

While the selected configuration is running or being debugged, **Run** turns into **Rerun** on a green button and **Stop** is a red button, as in JetBrains IDEs.

## The ▶ markers in the gutter

Languages find what can be run in a file: programs' entry points, tests, and groups of tests. Each gets a ▶ in the gutter, on its line. Clicking a ▶ opens a menu with **Run '…'** and, if the configuration type can be debugged, **Debug '…'**.

Running from a ▶ makes a **temporary configuration** with the ▶'s name and selects it in the title bar. If a configuration with the same settings already exists, that one is selected instead. OxIDE keeps the five most recent temporary configurations; save one to keep it for good (from the chooser's **Save '…' Configuration**, or with **Save** in Edit Configurations).

After a test run, a test's ▶ shows its latest result: a green mark if it passed, red if it failed. A ▶ for a group of tests shows red if any of them failed. See [Tests](doc:tests).

Files that define live previews also have a ▶ beside each preview; it shows the preview instead of running anything. See [Live previews](doc:live-preview).

## Edit Configurations

{{action:run.editConfigurations}}, in the **Run** menu, opens the **Run/Debug Configurations** dialog. It's also the last row of the title bar's chooser and of the **Run…** and **Debug…** lists, and the gear in the Run tool window's toolbar opens it at that run's configuration.

![Run/Debug Configurations: the configurations by type on the left, the selected one's settings on the right](screenshot:edit-configurations)

On the left, a toolbar and a tree of configurations, grouped by type (click a group's chevron to open or close it; temporary configurations are dimmed):

| Button | What it does |
|---|---|
| **Add New Configuration** | Choose a type, then fill in a new configuration of that type. |
| **Remove Configuration** | Removes the selected configuration. |
| **Copy Configuration** | Makes a copy of the selected configuration. |
| **Move Up** / **Move Down** | Changes the order. |

On the right, the selected configuration's form:

- **Name**, with **Store as project file** to share it (see below).
- The type's own fields, with hints in empty fields (such as "Project root") and help under them.
- **Environment variables**, separated by semicolons: `VAR=value; VAR1=value1`.
- **Debug adapter**, for types that can be debugged: the adapters your languages provide. **Default** uses the first one; "None installed" means no adapter was found.
- **Command line**: the exact command the configuration runs, or why it can't run yet (for example, a missing program).

A temporary configuration says it was made from a ▶ and offers **Save**. Only the last five temporary ones are kept; **Temporary configurations limit** in **Settings ▸ Advanced Settings ▸ Run/Debug** changes how many.

To group configurations, type a **Folder** name under a configuration's name: configurations with the same folder are listed together in a folder under their type (click its chevron to close it), and the run widget's list shows the folder beside each. Clear the field to take one out.

A configuration that can't run as it is (a required field empty, a program that isn't there) has a red mark on its icon in the tree; its **Command line** says why.

### Configuration templates

The tree's last group, **Templates**, has a template for each configuration type, as IntelliJ's **Edit configuration templates**. Choose one to edit its fields, environment variables, before launch steps and launch options as you would a configuration's (a template has no name or folder, and doesn't run). A new configuration of that type starts from its template, whether you add it with **Add New Configuration** or it's made from a ▶ in the gutter (the ▶'s own values, such as the command, go over the template's). Configurations you already have keep their values. Templates are kept with the project's workspace state; one you haven't changed is its type's defaults.

At the bottom, **Run** and **Debug** apply your changes, close the dialog and run or debug the selected configuration. **Cancel** (or Escape) throws your changes away, **Apply** keeps them and leaves the dialog open, and **OK** keeps them and closes it. When changes are applied, an empty name becomes "Unnamed" and a repeated name gets a number, such as "(2)".

## The project's environment variables

**Settings ▸ Build, Execution, Deployment ▸ Environment Variables** holds variables for everything OxIDE runs for the project: run configurations and tests, builds, debugging (the build and the program), language servers, and the profiles' syncs and tools. Write them as a configuration's are, `NAME=value` pairs separated by `;`: `LOG_LEVEL=debug;TARGET_DIR=out`. They're the project's own (not every project's). A configuration's own variables win over them. Changing them starts the language servers again, and syncs again, with the new ones.

## Configurations the project suggests

Some configuration types look at your project and suggest configurations, for example one for each program and test suite your build tool knows about. These **detected configurations** appear first in the list as soon as the project opens (and again whenever you open Edit Configurations), and the first one is selected if you haven't chosen anything.

Detected configurations aren't saved: they're worked out each time. If you edit one, your version is saved as your own configuration and takes its place, as the note in the dialog says. You can't remove a detected configuration (it would come back), but you can copy it.

## Configuration types

Each type has its own fields and makes its own command line. Types come from languages: a language's profile or language support typically adds a type for the project's build tool, which also makes the configurations behind its ▶ markers. Some types can be debugged and some read test results. See [Run configuration types](doc:reference-run-types) for the full list in your installation.

OxIDE itself always provides the **Program** type: any executable, with:

| Field | What it holds |
|---|---|
| **Program** | A name on your PATH, or a path. |
| **Arguments** | Separated by spaces; quote an argument that has spaces in it. |
| **Working directory** | Relative to the project; leave it empty for the project root. |

The Program type can't be debugged.

### Compound configurations

A **Compound** configuration runs several others together, as IntelliJ's does: a server and its client, say, or a program and a watcher. Add one with **Add New Configuration ▸ Compound**, then add the configurations it runs under **Run together** (each with **Remove**). Running it runs each one in its own Run tab, after that configuration's own steps before launch, and leaves the compound selected in the title bar. A compound has no command, environment or steps of its own, and can't be debugged yet. In `.oxide/run.toml` its `configurations` holds the names, one a line.

### Build pipelines

A **Build Pipeline** configuration runs several commands one after another as one build in the **Build** tool window: build a program, then package it, sign it and check it, say. Add one with **Add New Configuration ▸ Build Pipeline**. Under **Steps**, each step is a section you open and close by clicking its header (or pressing Space or Enter on it). A closed section shows the step's name and command line. Click **Add Step** for a new step: its section opens, ready to fill in. In a step's section:

- **Name**: what the Build window calls it.
- **Command line**: the program and its arguments (`codesign --sign "My ID" dist/App.app`). Quote an argument that has spaces in it. A step's command isn't run by a shell, so to use pipes or variables, make it `sh -c '…'`.
- **Working directory**: where it runs, relative to the project. Leave it empty for the pipeline's.
- **Environment variables**: added over the pipeline's, as `VAR=value; VAR1=value1`.
- **Continue the pipeline if this step fails**: when it fails, the steps after it still run. The pipeline finishes without failing and says how many steps failed.
- **Enabled**: turn it off to skip the step without removing it. The section's header says **Off**, and the Build window shows the step as skipped.

Steps run from the top. To move one, drag the grip (⠿) at the start of its header; a line shows where it will go. Or click the grip and press ↑ or ↓. Remove a step with the trash can at the right of its header. The pipeline's own **Working directory** and **Environment variables** apply to every step.

Run it from the title bar, or build it with {{action:build.buildConfiguration}}: either runs the pipeline in the Build window's **Build Output** tab. Each step is a row under the headline, showing whether it's running, finished, failed or skipped, when it ended and how long it took. A step that fails stops the pipeline, and the headline says which step it was, unless the step may fail. Select a step to see only its output (it keeps up while the step runs); select the headline to see the whole output. **Rerun** runs the pipeline again from its first step, and **Stop** stops the step that's running. A pipeline has no **Build** step before launch of its own (running it is building it). As another configuration's **Run Another Configuration** step, it runs and is waited for, and the configuration launches only if every step succeeded. It can't be debugged. In `.oxide/run.toml` its `steps` are an array of tables, each with a `name` and a `command`, plus `cwd`, `env`, `continue_on_failure = true` and `enabled = false` when they're set. OxIDE writes them one a line:

```toml
[[configuration]]
name = "Release"
type = "pipeline"
steps = [
  { name = "Build", command = "make release" },
  { name = "Lint", command = "make lint", continue_on_failure = true },
  { name = "Package", command = '"$PROJECT_DIR$/tools/package.sh" --sign', cwd = "dist", env = "MODE=ship" },
]

```

## Shared configurations: .oxide/run.toml

A configuration with **Store as project file** turned on is saved in the project, in `.oxide/run.toml`, so you can commit it and share it with everyone working on the project. Other configurations are kept in OxIDE's own state for the project, outside the project folder.

The file holds one `[[configuration]]` table per configuration: its `name`, its `type` (the type's id, such as `program`), its fields by key, and `env` for environment variables. Paths inside the project are written as `$PROJECT_DIR$`, so the file works wherever the project is checked out. For example:

```toml
# OxIDE run configurations shared with the project (Edit Configurations…).
[[configuration]]
name = "Serve"
type = "program"
program = "$PROJECT_DIR$/bin/serve"
args = "--port 8080 --verbose"
cwd = "web"
env = "LOG=debug;PORT=8080"
```

OxIDE rewrites the file when you apply changes in Edit Configurations, and removes it when no configuration is shared. If the file can't be read or written, OxIDE tells you in the status bar.

## The Run tool window

Running a configuration opens the **Run** tool window at the bottom ({{action:toolwindow.run}}). Each configuration gets a tab in the window's title row, with a ▶ before its name; the tab spins while its program runs.

The toolbar, from the left:

| Button | What it does |
|---|---|
| **Rerun** | Runs the configuration again in the same tab. With focus in the Run window, {{keys:editor.replace}} does the same, as in IntelliJ. |
| **Rerun Failed Tests** | For a test run with failures: runs just the failed tests again (see [Tests](doc:tests)). |
| **Debug** | Debugs the same configuration. |
| **Stop** | Stops the program (enabled while it runs). |
| **Find** | Opens a find field in the toolbar's row. |
| **Scroll to the End** | Jumps to the newest output. |
| **Clear All** | Clears the output. |
| **Edit Configuration…** | Opens Edit Configurations at this run's configuration. |

When nothing has run yet, the window says how to start a run: the ▶ in the editor's gutter, **Run** in the editor's context menu, or a run configuration ({{action:run.chooseRun}}; the link opens the list), with a link to this page.

### Reading the output

The output scrolls like the editor. The command line comes first, in grey italics. Then the program's standard output appears as it arrives, keeping its colours, with standard error in red. A `file:line` reference in the output is underlined: click it to open that place in the editor. Web addresses open in your browser.

While the view is at the end it follows new output; scroll up and it stays where you are. The console keeps the last 50,000 lines.

To find text in the output, click **Find** and type: it finds the newest match, ignoring case. Enter goes to the match above, and Escape closes the field.

### Typing into a running program

With focus in the Run window, what you type goes to the program's input. It's echoed in green at the end of the output: Backspace edits it, Return sends the line, Control-C interrupts the program and Control-D ends its input.

### When a program ends

When the program ends, the console prints "Process finished with exit code N" (if the program was killed by a signal, the code is 128 plus the signal, so Control-C gives 130). The tab stays, so you can read the output. Running the same configuration again reuses its tab and stops the old program if it's still running. Started anew (from a ▶, Run…, Run Anything or the Project tree) while it runs, OxIDE first asks **Process '…' Is Running**: **Stop and Rerun**, or **Cancel**; tick **Do not show this dialog in the future** to stop asking, or turn the question off and on in **Settings ▸ Advanced Settings ▸ Run/Debug ▸ Confirm rerun with process termination**. A **Rerun** (the title bar's, the Run window's) doesn't ask. None of this applies when the configuration has **Allow multiple instances** turned on in Edit Configurations (`allow_parallel` in `.oxide/run.toml`): then a run while one is under way gets a tab of its own, and only a tab whose run has ended is reused. Quitting OxIDE stops every program it started.

Closing a Run tab whose program still runs asks **Process '…' Is Running**: **Terminate** stops it, **Disconnect** closes the tab and leaves it running, **Cancel** keeps the tab. **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Process** answers for you instead (Terminate, Disconnect or Ask), as does **Do not ask again**.

You can have OxIDE play a sound when a run finishes or fails: see **Settings ▸ Appearance & Behavior ▸ Sounds** (**Run finished**, **Run failed**).

## Stop and Rerun

- {{action:run.stop}} stops the debug session if there is one, otherwise the run shown in the Run tool window. It's also the red **Stop** button in the title bar. A run is asked to stop as ⌃C would, so it can tidy up; if it's still going, press Stop again to end it at once (IntelliJ's Terminate).
- To run again, use **Rerun** in the title bar (while the selected configuration runs), **Rerun** in the Run tool window, or {{action:run.run}}.

## Startup Tasks

**Settings ▸ Tools ▸ Startup Tasks** lists run configurations, by name, that start when the project opens, in their order (a development server, a watcher). They're the project's own, and start only once you've trusted the project; a configuration the project detects is waited for while it's found.

## Before launch

Each configuration has a **Before launch** list in Edit Configurations: steps that run, in order, before the configuration itself. Each step is waited for, and if one fails the configuration doesn't launch (OxIDE says so in the status bar). The steps are:

- **Build**: builds the configuration without running it, as **Build Selected Configuration** does (see below). Configurations whose type can build start with this step, so a compile error shows in the Build window, with the first error in the editor, instead of in the Run window's output.
- **Build Project**: builds the whole project, as **Build ▸ Build Project** does (offered when the project has a build).
- **Run Another Configuration**: launches that configuration, after its own steps before launch, and waits until its program ends; it must end with exit code 0. A compound runs all of its configurations. A build pipeline runs as a build, and every one of its steps must succeed. OxIDE won't add a configuration that already launches this one before itself (such cycles aren't allowed, as in IntelliJ), and skips one that would launch a configuration already being launched.
- **Run External Command**: runs a command line in the project's folder, in a Run tab of its own named after it, and waits for it to end with exit code 0.
- **Launch Web Browser**: opens a web address in your browser (a server's page, say) and goes on without waiting.

Use **Move Up**, **Move Down** and **Remove** beside a step, or choose a step under the list and click **Add**. Remove every step for a configuration that should launch at once. Steps apply to running and debugging alike. In `.oxide/run.toml` they're the `before` list: `"build"`, `"buildProject"`, `"run:Name"`, `"command:line"` or `"browser:URL"`.

Under the list are IntelliJ's launch options:

- **Open run/debug tool window when started** (on unless you turn it off): the Run window opens when the configuration runs.
- **Focus run/debug tool window when started**: it also takes the keyboard focus, so you can type to the program at once.
- **Show the run/debug configuration settings before start**: each time you run or debug it, Edit Configurations opens at the configuration first; **OK**, **Run** or **Debug** there launches it, and **Cancel** doesn't.

In `.oxide/run.toml` these are `activate_tool_window`, `focus_tool_window` and `show_page`, written only when they differ from the defaults.

## Building

The **Build** menu builds without running anything:

- {{action:build.buildProject}} builds the whole project, with the build tool of the project's profile.
- {{action:build.buildConfiguration}} builds what the configuration selected in the title bar runs.
- {{action:build.stop}} stops a build under way.

A build opens the **Build** tool window at its **Build Output** tab. On the left, the build's headline (running, finished, or failed and why, with when and how long it took), then the compiler's errors and warnings, grouped under their files, each with its line. Double-click a message, or select it and press Enter, to open its place in the editor. When a message comes with a suggested fix, select it and click **Apply Fix** (the bulb in the strip on the left) to make the change; when it comes with several, Apply Fix lists them and makes the one you choose. On the right is the build tool's whole output, or, while a message is selected, that message's own text; select the headline to see the whole output again.

When a build fails, OxIDE opens its first error in the editor. Turn this off with **Automatically show first error in editor** in **Settings ▸ Build, Execution, Deployment ▸ Build**. The same message twice (a file built once for a program and again for its tests) is listed once.

**Rerun** in the strip on the left builds again ({{action:build.buildAgain}}), and **Stop** stops the build.

## The Build tool window

Some profiles report work such as syncing the project with its build tool in the **Build** tool window, at the bottom. It has a tab for each kind of work, each showing its last run as a tree of steps (each with a status icon and how long it took) beside the tools' output. Select a step to see only its output. Builds, and [build pipelines](doc:run-configurations#build-pipelines), have the **Build Output** tab (see [Building](doc:run-configurations#building)).

## Background tasks

Long-running work, such as indexing the project, a language server starting up or a profile syncing the project, shows at the right of the status bar: the first task's title, "+N" for any others, and a progress bar. Click it, or choose {{action:ide.showBackgroundTasks}} (**Window** menu), for a popup listing every task with its progress and what it's working on. The popup closes when you click it again, click elsewhere, or the last task ends.

Beside it, the `{}` button shows how your language servers are doing (green when ready, amber while starting or working, red when one is missing or stopped). Click it, or choose {{action:ide.showLanguageServices}}, to see each server's state with a **Restart** button; {{action:ide.restartLanguageServers}} restarts them all.
