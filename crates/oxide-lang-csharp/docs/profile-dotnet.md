---
id: profile-dotnet
title: C# and .NET
group: Languages
order: 95
summary: How OxIDE works with C# and .NET projects: the .NET tool window and its sync, NuGet packages, Roslyn's language server, running, testing and debugging with netcoredbg.
icon: Program.cs
---
OxIDE supports C# in two parts. The C# language is always on. It gives you highlighting, structure, Roslyn's language server, the gutter's ▶, the **.NET** run configuration type and debugging with netcoredbg. The .NET profile turns on when a project has a solution or a project file. It adds the **.NET** tool window, a sync that keeps the window up to date, and the **Restore NuGet Packages** command. See [Languages and profiles](doc:languages-and-profiles) for how languages and profiles fit together.

You need the .NET SDK installed (`dotnet` on your `PATH`, in Homebrew's folder, in `/usr/local/share/dotnet` or in `~/.dotnet`).

## When the .NET profile is active

The profile turns on when the project's folder contains a solution (`.sln` or `.slnx`) or a project (`.csproj`).

When you open a C# file on its own, OxIDE looks upwards from the file's folder and opens this folder as the project:

1. the nearest folder with a solution;
2. if there isn't one, the nearest folder with a `.csproj`;
3. if there's neither, the root of the file's repository.

Opening a `.sln` or `.slnx` opens its folder. Roslyn's language server loads the same folder, so the project and the server agree on what's in the solution.

## The .NET tool window

Open it with {{action:toolwindow.dotnet}}, or click **.NET** on the right-hand tool window stripe. It shows a tree with an entry for each project in the solution:

| Row | What it shows |
|---|---|
| A project | Its name, with what it is (`program`, `library` or `tests`) and its framework (`net11.0`, or several, such as `net8.0;net10.0`) on the right |
| Packages | The project's NuGet packages, with a count |
| A package | Its name and version. A version set centrally (`Directory.Packages.props`) or with `VersionOverride` is shown too |
| Projects | The projects it references, with a count |

Press Enter or double-click a project, or a referenced project, to open its `.csproj`.

![The .NET tool window: the solution's project, with what it builds (a program) and the framework it targets](screenshot:dotnet-window)

### Filtering the tree

Type in the **Filter projects and packages** field at the top. The filter ignores case and keeps any project, package or referenced project whose name contains what you type, with the match highlighted. If a project's own name matches, it's kept with everything in it. While a filter is in place every row is expanded. Clear the filter to get back the rows you had open before.

### Toolbar

| Button | What it does |
|---|---|
| **Sync .NET Projects** | Reads the solution and its projects again ({{action:dotnet.sync}}) |
| **Expand All** | Opens every row ({{action:tree.expandAll}}) |
| **Collapse All** | Closes every row ({{action:tree.collapseAll}}) |

A line above the tree says "Syncing…" until the first sync finishes. If the sync fails, it says ".NET sync failed:" and the reason. It says "No projects in this solution" when none were found, and "Nothing matches" when the filter hides everything.

## Syncing .NET projects

The sync reads your solution and projects for the .NET window. It runs:

- when the project opens;
- when you choose {{action:dotnet.sync}}, from the tool window's toolbar or Find Action ({{action:ide.findAction}});
- when a project file changes (a `.csproj`, the solution, or a shared MSBuild file such as `Directory.Build.props` or `Directory.Packages.props`), but only if its contents differ from what the last sync read. Saving a file without changing it doesn't start a sync, and nor do the files a build or restore writes in `obj`.

The sync takes these steps:

1. `dotnet --version`, to check the SDK runs;
2. for a solution, `dotnet sln list`, to find its projects; without one, the `.csproj` files up to four folders down (skipping `bin`, `obj` and hidden folders);
3. for each project, `dotnet msbuild` with `-getProperty` and `-getItem`, which asks MSBuild for the project's framework, what it is, and its package and project references, exactly as MSBuild sees them (shared `.props` files and central package versions included).

Nothing is built or restored, so a sync is quick. Each sync shows its steps in the **Sync** tab of the Build tool window ({{action:toolwindow.build}}), with the commands, any errors and how long each took. The last line counts the projects and package references found.

### Turning off sync on change

Go to **Settings ▸ Languages & Frameworks ▸ C# ▸ .NET** and turn off **Sync when a project file changes**. It's on by default. A sync still runs when the project opens and when you ask for one. See [Settings](doc:settings).

## Restoring NuGet packages

{{action:dotnet.restore}} (in Find Action) runs `dotnet restore` in the project's folder, then syncs. Its steps show in the Build window's Sync tab. Only one sync or restore runs at a time: starting one stops the other.

## Folders and file icons

The Project view excludes `bin` and `obj`, where builds put their output. Solutions (`.sln`, `.slnx`) and project files (`.csproj`, `.props`, `.targets`) have icons of their own. Project files, `.slnx` solutions and `.nuspec` files are highlighted as XML. See [The Project view](doc:project-view).

## Highlighting and structure

C# files (`.cs`, and `.csx` scripts) are highlighted in Rider's colors: declarations and calls of methods, types, type parameters, properties, fields, enum members, attributes, `///` documentation comments, contextual keywords such as `var`, `get` and `init`, interpolated strings, preprocessor lines, and the directives of file-based apps (`#:package`). Once Roslyn's server is running, its semantic colors are added on top.

Types and their members appear in the file's structure and in the breadcrumbs (for example `Program › Main()`), and they fold. `using` directives fold together. Comment Line and Comment Block use `//` and `/* */`. A file that starts with `#!/usr/bin/env dotnet` opens as C#.

## Roslyn's language server

Completion, diagnostics, navigation and semantic colors come from Roslyn's language server, the one Visual Studio Code's C# extension uses. Install it as a .NET tool (it's published on Microsoft's public package feed, not on nuget.org):

```sh
dotnet tool install -g roslyn-language-server --prerelease --add-source https://pkgs.dev.azure.com/azure-public/vside/_packaging/vs-impl/nuget/v3/index.json
```

If you already have Visual Studio Code's C# extension, OxIDE uses the server that comes with it. If neither is found, a notification shows the command above.

The server loads nothing until it's told what to, so OxIDE tells it: the solution in the server's folder, or else the projects in it. Projects should be restored (built once, or restored with {{action:dotnet.restore}}) for the server to know their packages.

### Implementation markers

C# files get the gutter's [implementation markers](doc:navigation#implementation-markers-in-the-gutter):

- **Interfaces** and their members, and **classes, structs and records**, get a down arrow once something implements or derives from them.
- **Abstract members** get a down arrow when implemented; **virtual** ones when overridden.
- **`override` members** get an up arrow straight away. Other members get one once OxIDE finds the interface member they implement, by following the type's base list to its definitions (up to three levels).
- An override of a method declared only on `object` (`ToString`, `Equals`) shows its up arrow, but there's nothing to go to: `object` isn't in the base list.

### Context actions

{{action:editor.showIntentionActions}} lists Roslyn's fixes and refactorings, and OxIDE's own where Roslyn has none: flipping a comparison's operands and De Morgan's law, merging nested ifs and turning a conditional expression into an if/else. {{action:editor.surroundWith}} offers if, if/else, while, do/while, for, foreach, try/catch, try/finally, using, lock and a block; {{action:editor.unwrap}} removes the statement around the caret, keeping its block.

## Running C# from the gutter

A ▶ appears in the gutter beside:

- a `static Main` method, or the first of a file's top-level statements;
- each test method marked with xUnit's (`[Fact]`, `[Theory]`), NUnit's (`[Test]`, `[TestCase]`, `[TestCaseSource]`) or MSTest's (`[TestMethod]`, `[DataTestMethod]`) attributes;
- each class with such methods, which runs all of its tests.

Clicking a ▶ (or {{action:run.runContext}} with the caret on it) makes a .NET run configuration that runs in the file's project folder:

| ▶ beside | Command |
|---|---|
| `Main` or top-level statements | `dotnet run` |
| The same, in a file that's in no project (a file-based app) | `dotnet run file.cs` |
| A test | `dotnet test --filter FullyQualifiedName=Namespace.Class.Method` |
| A test class | `dotnet test --filter FullyQualifiedName~Namespace.Class.` |

See [Run configurations](doc:run-configurations).

## The .NET run configuration type

The **.NET** type runs any `dotnet` command line. Its fields are:

| Field | Default | What it's for |
|---|---|---|
| **Command** | `dotnet` | The program to run |
| **Arguments** | `run` | The `dotnet` command and its arguments, for example `run --project src/App -- --verbose` or `test` |
| **Working directory** | the project root | Where the command runs |

When a .NET project opens, OxIDE also suggests configurations: `dotnet run <Project>` for each program, and `dotnet test` for the solution (or one for each test project when there's no solution). They're listed first under Run/Debug Configurations ({{action:run.editConfigurations}}).

## Tests and their results

A .NET configuration whose arguments start with `test` reports to the test runner. OxIDE adds `--logger console;verbosity=normal` (unless you've asked for a console logger yourself) and reads each test's result from it: passed, failed or skipped, with its time, and a failure's message and stack trace.

The test tree is laid out as Rider's: each class (with its namespace), its test methods, and a theory's cases under their method. When you rerun chosen tests, OxIDE replaces any `--filter` with one that names them. A theory's cases run with their method. Each test's ▶ in the gutter shows its latest result. See [Tests](doc:tests).

## Debugging with netcoredbg

Debugging uses netcoredbg, Samsung's open-source .NET debugger. Download its release for your platform from its GitHub page and unpack it into `~/.local/share/netcoredbg` (or `~/.netcoredbg`), or put `netcoredbg` on your `PATH`.

To debug, use {{action:debug.debugContext}} on a ▶, or choose a .NET configuration and {{action:debug.debug}}:

- a `dotnet run` configuration is built first (`dotnet build`, with the run's project, configuration and framework), and the program it builds is launched with the arguments that follow `--`. A project that targets several frameworks needs one chosen with `-f`;
- a `dotnet test` configuration runs the tests with their host waiting for a debugger, and netcoredbg attaches to it. The test runner's output appears in the Debug console.

Stopping the session ends the program, and for tests, the whole test run. Breakpoints, stepping, threads, the stack and variables work as described in [The debugger](doc:debugger).

## Tips

- If Roslyn's server reports missing types from a package, the project probably hasn't been restored: run {{action:dotnet.restore}}.
- A .NET configuration can only be debugged when its command is `run` or `test`.
