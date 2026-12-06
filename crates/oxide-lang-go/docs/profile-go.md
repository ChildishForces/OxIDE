---
id: profile-go
title: Go modules and workspaces
group: Languages
order: 94
summary: How OxIDE works with Go projects: the Go Modules tool window and its sync, Tidy and Download, gopls, running, testing and debugging with Delve.
icon: main.go
---
OxIDE supports Go in two parts. The Go language is always on. It gives you highlighting, structure, the gopls language server, the gutter's ▶, the **Go** run configuration type and debugging with Delve. The Go profile turns on when a project has a `go.mod` or `go.work`. It adds the **Go Modules** tool window, a sync that keeps the window up to date, and the **Go Mod Tidy** and **Go Mod Download** commands. See [Languages and profiles](doc:languages-and-profiles) for how languages and profiles fit together.

## When the Go profile is active

The profile turns on when the project's folder contains a `go.mod` (a module) or a `go.work` (a workspace).

When you open a Go file on its own, OxIDE looks upwards from the file's folder and opens this folder as the project:

1. the nearest folder with a `go.work`;
2. if there isn't one, the nearest folder with a `go.mod`;
3. if there's neither, the root of the file's repository.

gopls loads the same folder, so the project and the language server always agree on where the module or workspace is.

## The Go Modules tool window

Open it with {{action:toolwindow.go.modules}}, or click **Go** on the right-hand tool window stripe. It shows a tree with an entry for each module in the project. For a workspace, that's each module its `go.work` uses:

| Row | What it shows |
|---|---|
| A module | Its module path, with its Go version (`go 1.23`) on the right |
| A package | Its import path within the module. The module's own package is named by the last part of the module path. Commands (`package main`) have a run icon. On the right: `command` or `package` (with the package's name if it differs from its folder's), `· tests` if it has tests, or `error: …` if it couldn't be loaded |
| Dependencies | The module's requirements, with a count |
| A requirement | Its module path and version, `· indirect` for an indirect one, and `→` followed by what a `replace` line swaps in (another module and version, or a folder) |

Press Enter or double-click a package to open its first source file (or its first test file if it has no other files). Do the same on a module to open its `go.mod`.

![The Go Modules tool window: the module with its Go version, its command and package, and its dependencies with their versions](screenshot:go-modules-window)

### Filtering the tree

Type in the **Filter modules, packages and dependencies** field at the top. The filter ignores case and keeps any module, package or requirement whose name contains what you type, with the match highlighted. If a module's own path matches, it's kept with everything in it. While a filter is in place every row is expanded. Clear the filter to get back the rows you had open before.

### Toolbar

| Button | What it does |
|---|---|
| **Sync Go Modules** | Reads the modules again ({{action:go.sync}}) |
| **Expand All** | Opens every row ({{action:tree.expandAll}}) |
| **Collapse All** | Closes every row ({{action:tree.collapseAll}}) |

A line above the tree says "Syncing…" until the first sync finishes. If the sync fails, it says "Go sync failed:" and the reason. It says "No modules in this project" when no modules were found, and "Nothing matches" when the filter hides everything.

## Syncing Go modules

The sync reads your modules and packages for the Go Modules window. It runs:

- when the project opens;
- when you choose {{action:go.sync}}, from the tool window's toolbar or Find Action ({{action:ide.findAction}});
- when a `go.mod` or the `go.work` changes, but only if its contents differ from what the last sync read. Saving a file without changing it doesn't start a sync, and nor does a change to `go.sum`.

The sync uses the `go` tool. OxIDE looks for it on your `PATH` (and in Homebrew's folder), then at `/usr/local/go/bin/go`, where Go's installer puts it. The sync takes these steps:

1. `go version`, to check the tool runs;
2. for a workspace, `go work edit -json`, to find the modules the `go.work` uses;
3. `go mod edit -json` in each module, to read its path, Go version, requirements and replacements;
4. `go list -find -e`, to list each module's packages.

Nothing is built or downloaded, and imports aren't resolved, so a sync is quick and works offline. Packages that have errors are still listed, along with the error.

### The Build window's Sync tab

Each sync shows its steps in the **Sync** tab of the Build tool window ({{action:toolwindow.build}}). You see each step's title (for example "Reading go.mod", or "Reading lib/go.mod" for a module in a workspace), the command it ran, any errors and how long it took. The last line counts the modules and packages found. Use the tab's Rerun button to sync again, or its Stop button to stop a sync, tidy or download that's under way.

Only one of these jobs runs at a time: starting a new sync, tidy or download stops the one under way.

### Turning off sync on change

To stop OxIDE syncing whenever a `go.mod` or `go.work` changes, go to **Settings ▸ Languages & Frameworks ▸ Go ▸ Go Modules** and turn off **Sync when go.mod or go.work changes**. It's on by default. A sync still runs when the project opens and when you ask for one. This page only appears while the Go profile is active. See [Settings](doc:settings).

## Go Mod Tidy and Go Mod Download

You'll find both commands in Find Action ({{action:ide.findAction}}):

| Command | What it does |
|---|---|
| {{action:go.modTidy}} | Runs `go mod tidy` in every module of the project (each module of a workspace), then syncs |
| {{action:go.modDownload}} | Runs `go mod download` in every module, which fills the module cache so you can work offline, then syncs |

Their steps show in the Build window's Sync tab, with the module's folder in each title (for example "go mod tidy in app"). If `go mod` fails in a module, the job carries on with the others and then reports the failure. The `go.mod` and `go.sum` changes these commands make don't start a second sync, because they sync when they finish.

## Folders in a Go project

The Project view marks `testdata` folders as test resources: the `go` tool ignores them, and tests read from them. The profile doesn't exclude any folders. See [The Project view](doc:project-view).

## File icons and highlighting

`.go` files, `go.mod`, `go.sum`, `go.work.sum` and `go.work` all have the Go icon.

Go code is highlighted in GoLand's colors. That covers declarations of functions, methods, types, type parameters, constants and struct fields; calls to built-ins and methods; package names; and `true`, `false`, `nil` and `iota`. Once gopls is running, its semantic colors are added on top.

`go.mod` and `go.work` are highlighted too: directives are shown as keywords, module paths as modules and versions as numbers. `go.sum` and `go.work.sum` files are highlighted as well.

## Structure and folding

Functions, methods and types fold, and they appear in the file's structure (for example `Greeter`, `Greet()`, `main()`). Import, `const` and `var` blocks also fold, as do comments. In `go.mod`, `require` and `replace` blocks fold, and in `go.work`, `use` blocks fold. Comment Line and Comment Block use `//` and `/* */`.

## The gopls language server

Completion, diagnostics, navigation, inlay hints and semantic colors come from gopls, the Go team's language server. OxIDE looks for it in these places, in order:

1. your `PATH`;
2. `$GOBIN`;
3. the `bin` folder of each `$GOPATH` entry;
4. `~/go/bin`.

These are the places `go install` puts programs. An app started from the Finder has a short `PATH`, which is why the other folders are checked too.

OxIDE doesn't download gopls for you. If it isn't installed, a notification tells you how to install it:

```sh
go install golang.org/x/tools/gopls@latest
```

gopls runs for `.go` files, `go.mod` and `go.work`. Each file goes to the server for its nearest `go.work`, or its nearest `go.mod` if there's no `go.work`.

OxIDE starts gopls with these settings: semantic tokens, placeholders in completions, and inlay hints for parameter names, the types of assigned variables and composite literal fields.

![Completion in Go from gopls: a struct's fields and the methods of its fields' types, with their types, and gopls's postfix snippets such as print! and var!](screenshot:go-completion)

### Context actions

{{action:editor.showIntentionActions}} lists gopls's actions (add import, invert if, fill struct and switch, extract) with OxIDE's own: **Merge nested 'if's**, **Flip** a comparison's operands and **Apply De Morgan's law**. gopls's documentation, assembly and test-generation commands aren't listed there. {{action:editor.surroundWith}} offers if, if/else, for and a block; {{action:editor.unwrap}} removes an if, else or for around the caret.

## Running Go programs from the gutter

A ▶ appears in the gutter beside:

- `func main()` in a `package main` file;
- in a `_test.go` file, each `TestXxx`, `BenchmarkXxx`, `FuzzXxx` and `ExampleXxx` function. This follows the `go` tool's rule: the part after the prefix can't start with a lower-case letter, so `Test_x` counts and `Testify` doesn't;
- the `package` line of a test file, which runs all of the package's tests.

Clicking a ▶ (or {{action:run.runContext}} with the caret on the function) makes a Go run configuration that runs in the file's package folder:

| ▶ beside | Command |
|---|---|
| `func main()` | `go run .` |
| A test, fuzz test or example | `go test -run '^TestName$' .` |
| A benchmark | `go test -run '^$' -bench '^BenchmarkName$' .` |
| The `package` line | `go test .` |

The configuration is named after the test, or `go run <folder>` / `go test <folder>`. See [Run configurations](doc:run-configurations).

## The Go run configuration type

The **Go** type runs any `go` command line. Its fields are:

| Field | Default | What it's for |
|---|---|---|
| **Command** | `go` | The program to run. Change it to use a different `go` binary |
| **Arguments** | `run .` | The `go` subcommand and its arguments, for example `run ./cmd/app` or `test ./...` |
| **Working directory** | the project root | Where the command runs |

The configuration won't run with **Arguments** empty.

When a Go project opens, OxIDE also suggests configurations: a `go run` for each `main` package (named `go run <folder>`) and a `go test ./...`. They're listed first under Run/Debug Configurations ({{action:run.editConfigurations}}). If you edit a suggested configuration, it's saved as your own. For all run configuration types and their fields, see [Run configuration types](doc:reference-run-types).

## Go tests and their results

A Go configuration whose arguments start with `test` reports to the test runner. OxIDE adds `-json` to the command if you haven't (or set `-json=false` to get the plain text instead). The test tree then fills as tests run: each test, benchmark, fuzz test and example shows whether it passed, failed or was skipped, with its time and its own output. Go's package lines (`ok … 0.004s`, `FAIL`) and any build errors show as text in the run's output.

When you rerun chosen tests, for example Rerun Failed Tests or Run on tests in the tree, OxIDE replaces any `-run` in the command with one that names those tests (`-run '^(TestA|TestB)$'`). A subtest runs with its parent test. Each test's ▶ in the gutter shows its latest result. See [Tests](doc:tests).

## Debugging with Delve

Debugging uses Delve (`dlv`), which you need to install yourself; OxIDE doesn't fetch it. OxIDE looks for `dlv` in the same places as gopls: your `PATH`, `$GOBIN`, `$GOPATH/bin` and `~/go/bin`.

To debug, use {{action:debug.debugContext}} on a ▶'s function, or choose a Go configuration and {{action:debug.debug}}. Delve builds the program or test binary itself, so there's no separate build step. It starts in the configuration's working directory:

- a `go run` configuration is debugged as a program: the package or the single `.go` file it names, with any program arguments that follow;
- a `go test` configuration is debugged as a test binary. Test flags such as `-run`, `-bench`, `-count`, `-v`, `-short` and `-timeout` are passed to the test binary, and `-tags`, `-ldflags`, `-gcflags` and `-race` are used to build it.

Delve debugs one package at a time. A configuration with `./...`, several packages or several files can't be debugged, and neither can one whose subcommand isn't `run` or `test`. OxIDE says so instead of starting. If Delve can't start, for example because your Go version is too old for your Delve, its reason appears in the console and in a notification. Breakpoints, stepping, goroutines, the stack and variables work as described in [The debugger](doc:debugger).

## Tips

- In a workspace, the `go` tool may write `go.work.sum` while syncing, just as gopls does.
- If the Go Modules window reports an error for a package, the sync couldn't load it. The message is the one `go list` gave, and gopls usually shows the same problem as diagnostics in the editor.
- Run {{action:go.modDownload}} before you go offline, so your builds and gopls have every module they need.
