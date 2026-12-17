# Plugin API roadmap

What's still to come for OxIDE's plugin API: everything IntelliJ's plugin API offers that OxIDE can reasonably offer too, inside the guardrails it already has. This is the one place for open plugin API work (D-1797524143); everything else still to build is in [`ROADMAP.md`](../ROADMAP.md), including the plugin marketplace.

- **What plugins can do today:** [`plugins.md`](plugins.md).
- **The rules and designs that hold:** [`contributing/plugins.md`](contributing/plugins.md), [ADR 0018](adr/0018-plugin-api.md) (the plugin API) and [ADR 0025](adr/0025-plugin-api-growth.md) (how it grows).
- **The measurements behind them:** [`plugin-research.md`](plugin-research.md).

**The goal:** a third party can add a language, a build tool, an inspection or a tool integration that works as a built-in one does, without rebuilding OxIDE and without reaching past what the user allowed or slowing the editor down. IntelliJ's plugin API is the reference for what to cover, not for its shape: it lists 1,430 extension points (2026.3), many of them specific to its own internals. Extension points are named below without their `com.intellij.` prefix.

## The guardrails

Every item below fits these. One that turns out not to is changed or dropped; the guardrail stays unless the maintainers decide otherwise.

1. **Third-party code is a WASM component, or data** (D-043, D-566). No native libraries in OxIDE's process.
2. **Nothing beyond the sandbox without a declared capability** (ADR 0025, A1). The manifest's `[capabilities]` says what code may do. Reading the project is granted without asking; running programs, the network and writing outside the project are asked for once, with the full list, and again when the plugin's version changes. An undeclared capability's import fails.
3. **The UI thread never waits for a plugin** (D-043). Calls run on worker threads with a deadline, superseded ones are dropped, and an answer applies only to the text it was computed for. Nothing calls a plugin per token, per row or per frame.
4. **A failing plugin can't take OxIDE down.** An instance that traps is replaced, and what a plugin returns is checked and bounded before it's used.
5. **The host owns all state and draws everything** (D-061, D-565). Plugins describe, the host renders with its own widgets, theme and accessibility. No HTML, no webview, no raw drawing on the window.
6. **The interface only grows** (ADR 0025, B1). Each feature is a new world or interface that a component exports optionally. A published record, enum or function never changes shape; a breaking change is `@2.0.0` beside `@1`.
7. **One language API, two loaders** (ADR 0018). A contribution exists in `LanguageContributions` or the profiles' `Contributions` first, and plugins reach the same one. The workbench can't tell a plugin's from a built-in's.
8. **Platform crates name no language or tool** (D-070), and neither does the WIT.
9. **Idle stays at about 0% CPU.** Events are delivered when something happens; plugins get no timers to poll with.
10. **Safe Mode holds** (D-750). In a project that isn't trusted, no plugin runs a program, whatever the user allowed elsewhere.

**Data before code.** Where a manifest key or a tree-sitter query can express something, that comes first: it costs nothing to run, needs no capability, and can't hang.

## How to work an item

- `ROADMAP.md`'s "How to work an item" applies here too: check the item against the code first, and remove it here in the commit that finishes it.
- Each item is its own PR. It updates `docs/plugins.md`, and an item with code adds or extends an example in `plugins/`.
- A code feature's PR gives its measured cost per call, and tests what happens when the plugin is slow, traps, and returns nonsense.
- **Stages are in dependency order.** Stage 0 comes first. After it, stages 1 and 2 can go side by side; 3 needs 2, and 5 needs 4's `run`. Stage 6 needs only 0.

## Stage 0. Foundations

What later stages stand on, and two faults in what's there now.

- [ ] **`file_names` gives a language its files.** Today it only sets the icon: a language listing exact names and no extensions loads, but its files get no highlighting, comments or server, though `plugins.md` says otherwise. Map it to `LanguageContributions::file_types`, with `*` patterns and `#!` interpreters (`interpreters`).
- [ ] **A memory limit for each plugin instance.** Calls have deadlines, but nothing stops a component growing towards WASM's 4 GB. Set a `Store` limiter, as the HTTP Client's scripts have (`oxide-lang-http/src/scripts.rs`), and report hitting it as a plugin error.
- [ ] **Capabilities:** `[capabilities]` parsed and shown in Settings ▸ Plugins; the host functions each one gates; one consent dialog listing them all, built on D-379's, with a way to see and withdraw the answer. Say plainly that a plugin with the network can send what it reads.
- [ ] **Contribution hooks that can call a plugin.** Many are plain `fn` pointers (`InlaysContribution::find`, `DiagramContribution::render`, `EndpointsContribution::find`), which can't hold a plugin. Make each an `Arc<dyn Fn … + Send + Sync>` as its item needs it, as `GrammarMaker` already is, and check that it's only called off the UI thread.
- [ ] **Contributions without leaked strings.** The language API's `&'static str`s are leaked per run for plugins (D-378). This goes before stage 1 mirrors many more of them, and is what loading without rebuilding the window needs (stage 7).
- [ ] **Compatibility tests for each published interface.** A component built for 1.0 is kept as a fixture; keep one for each 1.x world, and fail the build if a published type changes shape.

## Stage 1. More contributions as data

Manifest keys for contributions the host already has. No code, and no new capability except where noted.

### Languages

- [ ] **Typing:** bracket and quote pairs (`pairs`), how statements end for Complete Current Statement (`statements`), and Enter's rules (continue a comment, indent after a pattern).
- [ ] **Folding and Structure by query:** `folds.scm` and `symbols.scm`, for shapes a list of node kinds can't express, and icons for symbols (`symbol_icons`) as a table. IntelliJ: `lang.foldingBuilder`, `lang.psiStructureViewFactory`.
- [ ] **Templates:** live templates with their contexts as queries, postfix templates, New ▸ file kinds and New Project templates. Live templates are already XML. IntelliJ: `defaultLiveTemplates`, `liveTemplateContext`, `codeInsight.template.postfixTemplateProvider`, `internalFileTemplate`.
- [ ] **Injections into other languages' files:** a query against another grammar, such as SQL in a Python call's string. Today a plugin injects only from its own language. IntelliJ: `multiHostInjector`.
- [ ] **The language server's extras:** its own requests as actions (`server_requests`), how Optimize Imports is asked, semantic token mapping as a table, and settings passed through from the plugin's own (below).
- [ ] **Small ones:** dictionary words, color scheme demo text (`scheme_demos`), code blocks edited as fragments, and files renamed with the symbol they're named after (`rename_files`).

### Tools

- [ ] **Plugin settings:** `[[setting]]` as `SettingDef`s, shown under Settings ▸ Plugins ▸ the plugin, searchable, stored with the user's or the project's settings, and passed to its calls. IntelliJ: `applicationConfigurable`, `projectConfigurable`.
- [ ] **A debug adapter** (`[[debug_adapter]]`): its command, transport and exception filters, consented as a server is. IntelliJ: `xdebugger`'s extension points.
- [ ] **Formatters:** an external formatter's command, taking the text on standard input (`Formatter`, D-1075). Needs `run`. IntelliJ: `formattingService`.
- [ ] **Linters:** a command and a pattern that reads its output as problems, shown as an inspection with a severity. Needs `run`. IntelliJ: `externalAnnotator`.
- [ ] **Console links:** patterns that turn output into links to files and web pages. IntelliJ: `consoleFilterProvider`.
- [ ] **Coding agents** (`[[agent]]`): an ACP agent's command, consented as a server is (ADR 0014).
- [ ] **Terminal completion** for a tool's commands and options (`shell_commands`).
- [ ] **Where to get a program that isn't installed:** a package name or release URL per platform with its SHA-256, offered when the server, adapter or formatter isn't found. OxIDE downloads it, after asking. It must not be a way around the consent to run it.
- [ ] **Documentation pages** in Help ▸ OxIDE Documentation (`docs`), marked as the plugin's.

**Done when** a language pack with no code has everything a built-in language's crate gives as data.

## Stage 2. Reading the project

What most code features need. All of it is `read = "project"`, granted without asking.

- [ ] **Documents as resources:** a handle to a snapshot of an open or closed file, read in pieces (text of a range, line and offset conversion, language, version), so a large file isn't copied whole on every call.
- [ ] **Syntax trees as resources:** walk nodes, find the node at an offset, and run a tree-sitter query in the host, injected layers included. A query runs under a limit of its own, since a deadline on the guest doesn't stop host work.
- [ ] **Files:** list, read and match by glob, leaving out what the project excludes. Paths are checked after links are followed, so nothing outside the project is reached.
- [ ] **Search:** text and regular expressions through the trigram index (`oxide-index`), with results in batches.
- [ ] **Semantic queries through the language server:** definition, references, hover, document and workspace symbols, diagnostics and call hierarchy, answered from the server already running. This is OxIDE's equivalent of resolving PSI references, and works for every language with a server.
- [ ] **Project facts:** its folders' kinds, the active profiles, modules and dependencies where a profile gives them (`project_model`), run configurations, and the current branch and changed files.
- [ ] **Events:** a file opened, changed, saved, created, moved or deleted; the project opened or about to close; settings changed; a run or test run finished; the branch changed. Declared in the manifest, coalesced, and delivered to one export on a worker thread. A plugin that declares none costs nothing. IntelliJ: `BulkFileListener`, `FileEditorManagerListener`, `ExecutionListener`, `postStartupActivity`.
- [ ] **A store for each plugin:** key-value, per project and global, with a size limit, deleted with the plugin. An instance's memory is lost when it's replaced, so this is where state lives. IntelliJ: `PersistentStateComponent`.
- [ ] **Derived data by file:** a plugin gives entries (key, value, offset) for a file's text; the host runs it when files change, stores them, and answers lookups. Design it after the items above are in use, measured on a large project. IntelliJ: `fileBasedIndex`.

**Done when** an example inspection reports a problem that depends on another file, found through the tree and the language server, without copying either file whole.

## Stage 3. Language features in code

Each is an interface of its own, gets stage 2's handles, and is merged with the language server's answers rather than replacing them.

### In the editor

- [ ] **Completion** (`completion`): items with snippets, documentation and further edits (`SourceItem`), asked beside the server. The popup never waits for a plugin: late answers join it, or are dropped if the caret has moved. IntelliJ: `completion.contributor`.
- [ ] **Intentions:** ⌥⏎ actions that aren't a problem's fix, offered for a range and computed in full only when chosen or previewed. IntelliJ: `intentionAction`.
- [ ] **Inspections over trees and projects:** an inspection given the document's and tree's handles, rather than its text; and one run over the whole project by Inspect Code. IntelliJ: `localInspection`, `globalInspection`.
- [ ] **Inlay hints and code vision,** computed for the file and cached by its version. IntelliJ: `codeInsight.inlayProvider`, `codeInsight.codeVisionProvider`.
- [ ] **Gutter markers** with an icon, a tooltip and targets to go to or an action. IntelliJ: `codeInsight.lineMarkerProvider`.
- [ ] **Documentation and parameter info:** hover's Markdown and signatures, drawn by the host's own popup. IntelliJ: `lang.documentationProvider`, `codeInsight.parameterInfo`.
- [ ] **Navigation:** go to declaration, find usages and related files, for links a server doesn't know (a route's name, a key in a config file). IntelliJ: `gotoDeclarationHandler`, `psi.referenceContributor`, `gotoRelatedProvider`.
- [ ] **Paste and drop:** what pasted text or a dropped file becomes, and checks on pasted code. IntelliJ: `copyPastePostProcessor`.
- [ ] **On-type edits:** a small edit after Enter or a typed character, applied when it arrives if the text hasn't changed, as a server's on-type formatting is. The key itself never waits: what has to happen at once is stage 1's data. IntelliJ: `typedHandler`, `enterHandlerDelegate`.
- [ ] **Formatting in code,** returning edits for a file or range, for languages with no formatter to run. IntelliJ: `lang.formatter`.
- [ ] **Abbreviations** expanded with Tab, as Emmet's are.

### Across files

- [ ] **Project edits:** edits, new files, renames and deletions in any project file the plugin has read, checked against the version it read and applied through `workspace_edit`, all or nothing, with a preview and one undo. Actions today can only change files they were handed.
- [ ] **Rename and move participants:** further edits when a symbol or file is renamed or moved, shown in the same preview. IntelliJ: `renamePsiElementProcessor`, `refactoring.moveHandler`.
- [ ] **Endpoints:** a web framework's routes for the Endpoints tool window.

### Pictures and tables

- [ ] **Diagrams:** a fenced block's source to SVG, with the theme's colors, as Mermaid's and PlantUML's are. The SVG is parsed with no outside references.
- [ ] **Tables:** a file's text to rows and back, shown in the table pane as CSV is.
- [ ] **Markup previews:** a file's text to the markup OxIDE's own document preview draws (`PreviewContribution`), as Markdown does. It's that preview's input only, not a way to draw a panel.

**Done when** a framework plugin (say, for a web framework's routes and templates) can offer completion, navigation, problems and fixes with no language server of its own.

## Stage 4. Running, debugging and testing

Adds the `run` capability: programs named in the manifest, found as servers are, started by the host with arguments as a list (never through a shell), in the project's environment. Each shows in the IDE's own consoles, so the user sees what ran.

- [ ] **Run a program:** start it, read its output in pieces, write to its input, stop it, and learn its exit code. It ends with the plugin or the project.
- [ ] **Run configuration types:** fields as data (`ConfigField`), and code that turns their values into a command. IntelliJ: `configurationType`, `runConfigurationProducer`.
- [ ] **Run points:** the gutter's ▶, first as a tree-sitter query, then in code. IntelliJ: `runLineMarkerContributor`.
- [ ] **Debug launches:** the adapter's launch arguments from a configuration, for stage 1's debug adapters.
- [ ] **Test output readers:** lines of output to test events, for the test tree, with failures' places and expected and actual values (`TestOutput`). Lines go to the plugin in batches. Common formats (TAP, JUnit XML, TeamCity messages) as data, with no code. IntelliJ: SM test runner's converters.
- [ ] **Coverage:** a run's coverage file read into covered lines, with lcov and Cobertura as data.
- [ ] **Before launch tasks** offered in run configurations. IntelliJ: `stepsBeforeRunProvider`.
- [ ] **Debugger value presentation:** how a type's values read in Variables, from the fields the adapter gave. IntelliJ: `xdebugger`'s value presentations.

**Done when** a plugin can add a test framework to a language OxIDE already has: the ▶, the run, the test tree and Go to Source.

## Stage 5. Build tools and projects

Profiles (`LanguageProfile`) from plugins, which today have none of their contributions.

- [ ] **Profiles as data:** marker files that detect the project, excluded folders, nested files, folder kinds, project-file icons, build files, environment variables, and settings merged over a server's.
- [ ] **Project sync:** load the project's model with progress and cancellation, reload it when its files change, and report steps and errors in the Build tool window (`BackgroundTask`, `ProjectReload`). IntelliJ: `externalSystemManager`.
- [ ] **Build Project** and its output read as problems. IntelliJ: `projectTaskRunner`.
- [ ] **Libraries and the project model:** dependencies for External Libraries, and modules for agents' tools.
- [ ] **Run Anything, REPLs, and tests in a file or folder.**
- [ ] **Completion, declarations and checks in the tool's files,** such as a manifest's package names and versions, through stage 3's interfaces.
- [ ] **Commit checks:** a check or fix over the files being committed, with a checkbox in the Commit window. IntelliJ: `checkinHandlerFactory`.
- [ ] **The network,** for package registries and the like: requests to the hosts in `network = […]` through `oxide-net`, so the user's proxy and certificates apply, with limits on size and time, redirects held to the listed hosts, and the machine's own and private addresses refused unless listed.

**Done when** the Zig example has a `build.zig` profile: detected, synced, built, run and tested.

## Stage 6. Asking and showing, without layout

ADR 0025's C1: the host draws these with its own widgets, so they need no component API.

- [ ] **Notifications** with actions, in groups the user can silence. IntelliJ: `notificationGroup`.
- [ ] **Prompts:** a text field with validation, a confirmation, a choose-from-list popup with search, and a file or folder chooser. Shown only for something the user started, so a plugin can't interrupt typing.
- [ ] **Forms:** a dialog from a list of fields, the same fields settings and run configurations use.
- [ ] **Progress** for a long call, with a Cancel button, in the background tasks indicator. Waiting for the user doesn't count towards a call's deadline.
- [ ] **Notices over an editor,** with actions. IntelliJ: `editorNotificationProvider`.
- [ ] **Status bar:** a label with a list of choices. IntelliJ: `statusBarWidgetFactory`.
- [ ] **Search Everywhere:** results for a query, in a section or tab of the plugin's, never holding up the others. IntelliJ: `searchEverywhereContributor`.
- [ ] **Project view decorations:** a color, a label or a badge on files, computed in batches and cached until the plugin says they changed. IntelliJ: `projectViewNodeDecorator`.
- [ ] **More places for actions:** other context menus (editor tabs, the gutter, the Commit window, the Git log), and submenus. New places need a new type beside `action-place`, which is published.
- [ ] **Tools for coding agents:** a plugin's functions offered through the IDE's MCP server, with the IDE's confirmations and no more access than the plugin has. IntelliJ: its MCP Server plugin's tools.

## Stage 7. Lifecycle and writing plugins

- [ ] **Installing, removing and switching without rebuilding the window:** contributions added and taken away live, as profiles' are. Needs stage 0's strings. IntelliJ: dynamic plugins.
- [ ] **Discovery reading a plugin's manifest and component as one snapshot:** a replacement landing between the two reads is still possible, though installs now stage in hidden folders (D-1797094242).
- [ ] **Removals interrupted after the folder was moved aside:** found at startup and put back (not deleted: what was moved wasn't yet checked to be what the user agreed to remove), or kept and shown if the slot was taken meanwhile (D-1797206982).
- [ ] **What a plugin costs:** time and memory per plugin in Settings ▸ Plugins, its errors and log in one place, and an offer to turn off one that keeps failing. `OXIDE_TRACE_STALLS` names the plugin behind a slow step.
- [ ] **Reload while developing:** a plugin on `OXIDE_PLUGIN_PATH` loads again when its files change.
- [ ] **An `oxide plugin` command:** `new` (from a template), `check` (the manifest, its queries against the grammar, and the component's worlds), and `pack` (a `.oxideplugin`).
- [ ] **A Rust crate for plugin authors** over the WIT: bindings, builders and the examples' shared helpers, versioned with the interface.
- [ ] **A test harness:** run a plugin's inspections, actions and completion on sample files without a window, in the plugin's own CI.

## Waiting on the maintainers' decisions

Nothing here is built until it's decided; each starts with an ADR or an answer.

- [ ] **A design system and a public component API for plugins' UI,** starting with an ADR (D-061). It unlocks tool windows, panels, custom dialogs and settings pages with layout, and custom file editors. D-565 chose its model: a declarative widget tree, plus surfaces, rendered by the host. Measure a plugin updating a 10,000-row tree first.
- [ ] **Trees in the Services tool window before that ADR.** Its contents are already nodes, actions and details that the host draws (`ServiceProvider`), so a container or cloud plugin could work early. ADR 0025's C1 says tool windows wait, so this needs a yes. *Recommended: yes.*
- [ ] **How finely `read` is divided.** A1 grants the whole project without asking. Files that usually hold secrets (`.env`, keys) could be left out unless declared. *Recommended: leave them out, and ask.*
- [ ] **Writing outside the project** (`write`): which folders a plugin can name, and whether it's needed at all once it has a store and can run programs. *Recommended: wait for a plugin that needs it.*
- [ ] **Programs shipped inside a plugin.** A bundled helper runs outside the sandbox with the user's permissions, must be built for each platform, and on macOS must be signed and notarized by its author. *Recommended: only programs installed separately, until the marketplace can check signatures.*
- [ ] **Extension points declared by plugins,** for other plugins to use. ADR 0025 leaves them out until a plugin needs one. The host would pass the calls along, with neither plugin gaining the other's capabilities.
- [ ] **Other version control systems.** OxIDE's is built on Git throughout, so a provider interface is a project of its own. *Recommended: not for now.*

## Not planned

Asked for often enough in other IDEs to say why not.

- **Running IntelliJ's own plugins:** they need a JVM and the IntelliJ Platform's classes.
- **Native libraries from third parties:** a crash or a hostile one takes the IDE, and on macOS they'd mean turning off library validation (D-043).
- **HTML or webview panels:** a second UI model beside the host's (ADR 0025, C3).
- **Replacing or patching OxIDE's own features,** such as another editor component or overriding a built-in service. Plugins add; the user turns built-in features off in Settings.
- **An equivalent of PSI:** a typed, resolved tree for every language would be a very large interface to keep stable forever. Syntax comes from tree-sitter and meaning from language servers (stage 2).
- **Code on the typing or drawing path:** a key, a frame or a row never waits for a plugin (guardrail 3).
- **Integrations that live in the operating system's own frameworks,** such as Swift previews: they stay first-party (ADR 0018).
