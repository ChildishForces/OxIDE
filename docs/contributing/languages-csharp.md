# C# and .NET

`oxide-lang-csharp` serves C#, with Roslyn's language server, and its tooling (`src/tooling/dotnet/`) covers .NET solutions, projects and NuGet packages through `dotnet`. The language model is in [languages.md](languages.md) and [ADR 0021](../adr/0021-languages-own-their-tooling.md); language servers in general are in [`../core.md`](../core.md); C# debugging (netcoredbg) is in the run-debug-test guide (D-458).

## The grammar

- tree-sitter-c-sharp 0.24 (MIT) for `.cs`, `.csx`, and scripts with `#!/usr/bin/env dotnet`. Upstream's leading `(identifier) @variable` is dropped (D-456, maintainer).
- Highlighting in Rider's Darcula colors: methods' declarations and calls as functions; types where a type goes, type parameters, properties (and PascalCase member accesses), fields, enum members as constants; attributes as annotations; `///` as doc comments; built-in types, `var`, `nameof` and `value` as keywords; `{ }` in interpolations keyword-colored; preprocessor lines and .NET 10's `#:package` directives. Roslyn's semantic tokens layer over it (D-456).
- Types and members are symbols and sticky headers; a file-scoped namespace isn't a symbol (Rider's structure starts at the types); `using`s fold together (D-456).
- `.slnx` and `.nuspec` open as XML (D-459).

## Roslyn's server

- The maintainer chose Roslyn's server (`roslyn-language-server`, Microsoft, MIT) over csharp-ls. It's installed as a .NET tool from Microsoft's public `vs-impl` feed (not nuget.org; the install command is the hint), else VS Code's copy (`ms-dotnettools.csharp-*/.roslyn`) is used (D-456, maintainer).
- It's started through `dotnet` with its assembly, `--stdio` and a temp log folder (`launch_for`), because its app host finds .NET only in default places and fails with Homebrew's unless `DOTNET_ROOT` is set; it targets .NET 10 with `rollForward: Major` (D-456).
- It loads nothing until told: `solution/open` with the root's `.slnx`/`.sln`, else `project/open` with projects up to four folders down (skipping `bin`, `obj` and dot-folders). It's rooted at the nearest solution's folder, else a project's, else the repository (`oxide_lang_csharp::dotnet_root`). Not done: answering `workspace/_roslyn_projectNeedsRestore` (answered with nothing); Razor (D-456, D-459).
- Found while documenting and not fixed at the time: Roslyn's server (a .NET tool on `PATH`) never started in a snapshot (D-1066).

## Editing

- Hierarchy (`queries/hierarchy.scm`): interfaces are `@interface`; classes, structs and records `@type`, with their base lists as supertypes; interface methods (a default body: provided), properties and events; `override` is certain, `abstract` abstract, `virtual` overridable, other methods and properties candidates (implementation is implicit in C#). Default strategies, since Roslyn has no "go to base". Known gap: an `override` of a method only `object` declares shows I↑ with no target (D-494, maintainer).
- Intentions: ifs (else as a direct block), `?:`, binary, `!`, booleans by text; calls, `new`, assignments, `++`/`--` and `await` are effects; only `=` counts as the assignment in if ↔ ?: rewrites. Surround With: if, if/else, while, do/while, for, foreach, try/catch, try/finally, using, lock, block; Unwrap the same statements. Live, Roslyn's own invert and De Morgan win by dedupe; OxIDE adds flip and if → ?: (D-511, D-517).
- Roslyn's actions carry no id, so they can be disabled only by title (D-984).

## Running and tests

- Runnables (`runnables.rs`, as Rider's gutter): `static Main`; a file's top-level statements (▶ on the first); test methods with xUnit, NUnit or MSTest attributes (`Fact`, `Theory`, `Test`, `TestCase`, `TestCaseSource`, `TestMethod`, `DataTestMethod`, qualified or with `Attribute`) and their classes. A test's path is its class's full name as test tools name it (nested classes joined by `+`), then the method (D-457).
- The .NET run type (`run.rs`, id `dotnet`): a `dotnet` command line and working directory. From the gutter, in the file's project folder: `dotnet run`, or `dotnet run file.cs` for a .NET 10 file-based app outside any project; `dotnet test --filter FullyQualifiedName=Ns.Class.Method` (or `FullyQualifiedName~Ns.Class.` for a class). Detection reads `.csproj`s: `dotnet run <Project>` per `Exe`/`WinExe`, `dotnet test` for the solution or each test project (D-457).
- `dotnet test` gets `--logger console;verbosity=normal` (unless it names a console logger): it needs nothing installed and prints results as they finish (TRX needs a file read at the end). Its `Passed`/`Failed`/`Skipped <name> [time]` lines become events, a failure's `Error Message:`/`Stack Trace:` attached when the next result or the summary arrives; names nest as Rider's (`Ns.Class::Method`, theory cases under their method); reruns swap in a `--filter`. Not verified: NUnit's and MSTest's output, Microsoft.Testing.Platform's `dotnet test` (D-457).

## The .NET tooling

- Active for a `.sln`, `.slnx` or `.csproj`. Sync is a `BackgroundTask` running `dotnet --version`, `dotnet sln <file> list` (else `.csproj`s up to four folders down), then per project `dotnet msbuild <project> -getProperty:TargetFramework,TargetFrameworks,OutputType,IsTestProject,AssemblyName -getItem:PackageReference,PackageVersion,ProjectReference`. It uses MSBuild's evaluation, not a reading of `.csproj` files, so `Directory.Build.props`, imports and central package management count (versions: the reference, else `VersionOverride`, else `Directory.Packages.props`); nothing is built or restored; about 130 ms a project. Kinds: `tests` (`IsTestProject`), `program` (`Exe`/`WinExe`), `library` (D-459).
- It runs on start, on demand, and when a project file, the solution or a shared `.props`/`.targets` changes (not under `obj`/`bin`); Settings ▸ Languages & Frameworks ▸ C# ▸ .NET can turn auto-sync off; `DOTNET_NOLOGO` is set (D-459).
- The .NET tool window (right) shows projects (`program · net11.0`), packages with versions and referenced projects; Enter opens a `.csproj`. Restore NuGet Packages runs `dotnet restore`, then a sync (file changes don't start a second sync meanwhile). `bin` and `obj` are excluded; solution and project files get OxIDE's icons. User docs: `docs/profile-dotnet.md`. Not done: adding or updating packages (needs nuget.org), F# and VB, solution folders (D-459).

## Superseded and historical decisions

None: every C# decision above is current.
