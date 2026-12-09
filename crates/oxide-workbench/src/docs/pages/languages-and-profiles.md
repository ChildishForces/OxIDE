---
id: languages-and-profiles
title: Languages and profiles
group: Languages
order: 90
summary: How OxIDE supports a language (its language, always on, and its profile, on when it fits the project), switching profiles, language servers and syntax highlighting.
---
Everything OxIDE knows about a particular language comes in two parts: the **language** itself, which is always on, and a **profile** for its build tool, which turns on when it recognizes your project. This page explains the difference, how to choose which profiles are active, and how language servers and syntax highlighting work. For the languages installed in your OxIDE, see the [languages reference](doc:reference-languages).

## Languages

A language is what OxIDE knows about a kind of file. Every installed language is active in every project, so a file of any language you have installed is highlighted and understood wherever you open it. A language can bring:

- **Syntax highlighting**, code folding, sticky lines, and the symbols shown in the Structure tool window and the breadcrumbs.
- **Comments**: what {{action:editor.commentWithLineComment}} and {{action:editor.commentWithBlockComment}} insert.
- **File icons** for its source files in the Project view and on editor tabs.
- **Its language server**, which gives completion, errors and warnings, navigation, hover documentation, rename, formatting and more.
- **Its debug adapter**, for the [debugger](doc:debugger).
- **Runnables**: the ▶ in the gutter beside a program's entry point or a test, and the [run configuration types](doc:reference-run-types) that run and debug them.
- **New project templates** offered by **File ▸ New Project…**.
- **Previews** or table views for files it can show rendered.
- **Settings** of its own, under **Settings ▸ Languages & Frameworks**.

A language recognizes its files by their extension, and some by their name or, for a file with no extension, by the program named on its first `#!` line.

## Profiles

A profile is OxIDE's support for a build tool or project system. It's active when it detects your project, usually by a file at the project's root such as a build manifest. A profile can bring:

- **Tool windows**, for example a tree of your project's packages and their dependencies.
- **Project sync**: reading the project's structure from its build tool when the project opens and when its build files change, with the steps shown in the Build window's Sync tab.
- **Actions**, which you can find with {{action:ide.findAction}}.
- **Excluded folders**, such as build output, which search, Find in Files and the file watcher leave out. The Project view still lists them, and reads their contents only when you expand them.
- **Folder kinds**, such as test resources, marked in the Project view.
- **Icons** for the build tool's own files.
- **Language server settings** that suit the tool, merged over the language's own.
- **Other views** of the project in the Project tool window, and **live previews** in the Preview tool window.

### When build files change

As in IntelliJ, **Settings ▸ Build, Execution, Deployment ▸ Build Tools ▸ Reload project after changes in the build scripts** (per project) decides when a profile syncs again after its build files change:

- **External changes** (the default): changes made outside OxIDE's editors, such as a pull, a checkout or another app, sync at once. Changes you make in OxIDE wait for you.
- **Any changes**: every change syncs at once, saving in OxIDE included.
- **Never**: every change waits for you.

While changes wait, the build file's editor shows a floating **Load Changes** button at its top right ({{action:ide.loadBuildChanges}}; its tooltip names the build tool). It shows as soon as you edit the file, before you save. Clicking it saves the build files you're editing and syncs. Syncing another way, from the tool's window, hides it too.

Several profiles can be active at once: a project with two build tools gets both. Each profile has a page of its own in the **Languages** section of this documentation, describing what it detects, its tool windows, its actions and its language server.

## Choosing the active profiles

The title bar has a profile picker after the branch. It offers:

- **Automatic**, the default, which uses every profile that fits the project. Its label lists them, for example "Automatic (A + B)", or "Automatic (none)" when none fits.
- Each installed profile on its own, whether or not it detected the project.

The same choice is the per-project setting **Settings ▸ Languages & Frameworks ▸ Profile**. It's remembered with the project.

A change applies at once, without reopening the project:

- the profiles that are no longer active take their tool windows, actions, settings pages, excluded folders, file icons and previews away, and the new ones add theirs;
- the Project view is read again, and search and the index start again with the new excluded folders;
- language servers whose settings changed restart with the new ones.

Settings you made for a profile are kept while it's inactive and come back with it.

Some tooling isn't about the kind of project but about a tool installed on your machine, such as a container engine. Such tooling is always on wherever its tool is installed, whatever profiles the project uses. It isn't offered in the picker, and Automatic's label doesn't list it.

## Which folder is the project

When you open a folder, that folder is the project. When you open a single file, OxIDE uses the project a profile says the file belongs to (its build tool's project or workspace), else the nearest folder above it that holds a Git repository, else the file's own folder.

## Language servers

Most code insight comes from each language's language server, a separate program OxIDE talks to in the background. OxIDE never waits on a server while you type: results show up when they're ready, and only if they still apply to the text on screen.

### How a server starts

A server starts when you open the first file it handles, and each project root it works in gets its own. OxIDE looks for the server's program:

1. where the language says to look (a language may pick a program for your project, such as one installed in the project itself);
2. the copy installed from **Settings ▸ Components** (see [Installing servers and tools](#installing-servers-and-tools));
3. on your `PATH`, and in the usual places programs are installed (your package managers' folders and the like), so it's found even when OxIDE was started from the Dock or the Finder;
4. for a server distributed as a package, OxIDE can fetch and run it with your package manager when it isn't installed.

A server that can't be found or fetched shows as not found, and where the language knows how to install it, a notification says how. Language-specific details, such as which setting holds the server's path, are on each profile's page.

Some servers aren't programs you install but downloads OxIDE manages. The first time you open a file such a server handles, OxIDE asks "Download …?", saying what it is, how big it is and where it comes from. If you agree, OxIDE downloads it in the background, checks it against its published checksum, unpacks it into OxIDE's own data folder, and starts the server when it's ready; notifications say when it starts and if it fails. Nothing is installed anywhere else, and the download is kept for next time. If you choose **Not Now**, OxIDE remembers that until a newer version of the download is needed.

A language server that comes from a [plugin](doc:plugins) asks first: OxIDE shows "Allow … to run a program?" with the command it would run, and remembers your answer until the plugin's version or the command changes.

### Installing servers and tools

**Settings ▸ Components** has a card for each language that has tools to install: its *bundle*. A bundle is everything the language uses, such as its language server and debugger, plus what those need to run, such as Go's toolchain for gopls and Delve, Ruby 3 for ruby-lsp, or uv for esbonio. Each card says **Ready** when everything is there, or what's missing.

- **Install All** installs everything the bundle is missing, in order: what a tool needs comes first.
- **Show Parts** lists each part: what it is (runtime, language server, debugger or tool), whether it's installed and where, and where it comes from. Each part has its own buttons:
  - **Install** installs it, after anything it needs that isn't there yet.
  - **Update** appears when there's a newer release than the copy OxIDE installed, or for a tool a package manager installs, which updates it.
  - **Install Here** appears when a server or debugger is already installed somewhere else (on your `PATH`, say) and you'd rather have OxIDE's own copy.
  - **Remove** deletes OxIDE's copy.
  - **Project Page** opens the tool's website.

A button that started an install spins until it's done, and the part says how it's going ("Downloading… 40%") or why it failed.

Where OxIDE gets each part:

- **Releases:** most tools, and Go's toolchain and uv, are downloaded from the latest release of their own project. Each download is checked against the SHA-256 checksum the project publishes (a release without one is refused) and kept in OxIDE's data folder.
- **A language's installer:** some tools are installed with what they need, into OxIDE's folder: gopls and Delve with `go install`, ruby-lsp with `gem install`, esbonio with `uv tool install`. OxIDE uses the copy of Go, Ruby or uv the bundle installed or found.
- **Your system's package manager:** a runtime with no release of its own comes from Homebrew on macOS or winget on Windows, such as Ruby. On Linux the card shows the `apt` command to run yourself, since it needs an administrator. macOS's own Ruby is too old for ruby-lsp, so it isn't counted.
- **By hand:** Nix needs an administrator to install, so its part has **Get It…**, which opens its download page. nil waits until Nix is installed.

OxIDE uses its own copies first for language servers. For other programs, such as the `go` a run configuration runs, the one on your `PATH` comes first and OxIDE's copy is used when there's none. A server that wasn't found when you opened a file starts as soon as its tool is installed. The "isn't installed" notification also points to this page.

### Language Services

The language services button at the right of the status bar shows the language servers working on the current file: each one's language icon, with a dot for how it's doing: green when it's ready, amber while it's starting or working, gray when it's stopped, red when something's wrong (it failed to start, or stopped by itself lately). With no server on the file, it shows `{}`, with a dot for the worst state of them all. Hover it to see the file's servers and their states.

Click it, or choose **Window ▸ Show Language Services** ({{action:ide.showLanguageServices}}), for the **Language Services** popup:

- **Running on Current File:** the servers working on the file in the editor ("No Services" if there are none);
- **Running on Other Files:** every other server;
- **More Languages…:** opens **Settings ▸ Plugins**, for languages from plugins.

Each server shows its icon, its name and version, and what it's doing when it isn't ready ("Starting…", indexing progress, why it isn't running). Move the mouse over a server, or select it with the arrow keys, for its buttons:

- **ⓘ** (red), when something's wrong: its tooltip says what; click it for the server's log;
- **Restart:** stops the server and starts it again;
- **Settings:** opens its language's page in **Settings ▸ Languages & Frameworks**.

Clicking a server, or pressing Enter, also opens its log.

**Window ▸ Restart Language Servers** ({{action:ide.restartLanguageServers}}) restarts all of them. A restarted server is sent your open files again, and errors, colors and hints come back once it's ready.

A server that stops by itself while it's working (it ran out of memory, or crashed) is started again, and a notification says so with the last thing it wrote; if it stops three times in three minutes, it's left stopped until you restart it. A server that hasn't finished starting after two minutes is stopped and marked failed; **Settings ▸ Languages & Frameworks ▸ Language Servers ▸ Wait for a language server to start** sets how long (0 waits as long as it takes). A server's errors and warnings for you (its `window/showMessage`) are notifications too. Each of these notifications has **Show Log**, which opens the server's log.

#### The Language Services tool window

The **Language Services** tool window, at the bottom (its `{}` button shows in the stripe while there are servers), lists every server with how it's doing. Select one to see:

- **Log:** what the server wrote to its error output, the messages it logged (marked `[Error]`, `[Warn]`, `[Info]` or `[Log]`), and OxIDE's own lines about it: when it was started, with its command line, folder and process, when it was stopped, how its process ended (its exit code, or the signal that killed it) and why it didn't start. Each line has its time, and errors are red. The log follows as lines arrive, and lasts across restarts, so a server that stopped still shows why. It keeps the last 20,000 lines.
- **Messages:** every message between OxIDE and the server, both ways, once **Trace Messages** is on (it's off by default, as tracing costs a little). Each `→` is OxIDE's, each `←` the server's.
- **Details:** its name, state, command, folder, language and process ID.

The toolbar has **Restart** (**Start** for a server that isn't running), **Stop**, **Clear Log** and **Settings**; the server's right-click menu has those, **Copy Log** and **Trace Messages**. A stopped server stays stopped, even as files of its language open, until you start it again.

While a server is starting or indexing, its progress also shows in the background tasks indicator at the right of the status bar (**Window ▸ Show Background Tasks**, {{action:ide.showBackgroundTasks}}).

### Server settings

A language's server settings (the program's path, which hints it shows and the like) are on its page under **Settings ▸ Languages & Frameworks**. Changing one restarts the server. **Settings ▸ Editor ▸ Inlay Hints ▸ Show inlay hints** turns inlay hints off for every language.

What the servers give you is described on the editing pages: [completion](doc:completion), [code actions](doc:code-actions), [navigation](doc:navigation) and [problems](doc:problems).

## Syntax highlighting

Highlighting comes from the language's grammar, so it works without a language server and before one is ready.

- **Colors on the first frame**: a file of ordinary size is colored as it opens. A very large file opens at once and is colored a moment later; typing is never held up.
- **Code inside code**: code blocks in documentation comments, code embedded in another language and the like are highlighted in their own language.
- **Semantic colors**: once the language server is ready, its knowledge of each name is painted over the grammar's colors, so, for example, a type and a variable with similar-looking names get their own colors. As in IntelliJ, static items are shown in italics, mutable variables underlined and deprecated items struck through, where the server reports them. Lines you've just edited keep the grammar's colors until the server catches up.
- **The theme decides the colors**: highlighting follows the theme, and a theme of your own can change any of it (see [Appearance](doc:appearance#making-your-own-theme)).

## Languages from plugins

Plugins can add languages too: grammars and highlighting, file types, comments and a language server, used exactly as a built-in language's are. See [Plugins](doc:plugins).
