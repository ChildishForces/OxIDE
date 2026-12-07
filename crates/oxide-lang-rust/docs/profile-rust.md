---
id: profile-rust
title: Rust and Cargo
group: Languages
order: 91
summary: How OxIDE works with Rust and Cargo projects, covering the language server (Rust Glancer or rust-analyzer), the Cargo tool window, Cargo sync, Clippy on save, running, testing and debugging.
icon: main.rs
---
OxIDE's Rust support comes in two parts. The **Rust language** is always on. It provides highlighting, the language server (Rust Glancer, or rust-analyzer if you choose it), the ▶ markers in the gutter, the Cargo run configuration type and debugging with lldb-dap. The **Rust profile** turns on when the project is a Cargo project. It adds the Cargo tool window, Cargo sync, Clippy on save, Cargo's file icons and the excluded `target` folder. For how languages and profiles fit together, see [Languages and profiles](doc:languages-and-profiles).

Rust code is analyzed by **Rust Glancer** unless you choose **rust-analyzer**. Rust Glancer keeps what it learns about your project on disk rather than in memory, so it takes under 100 MB where rust-analyzer takes a gigabyte or more, and a project it has seen before is ready almost at once. It does less than rust-analyzer, though, and some of what this page describes works differently with it: most importantly, problems show after you save, not as you type. [The language server](#the-language-server) compares the two and says how to switch.

## When the Rust profile is active

The profile is active when the project's folder has a `Cargo.toml`, or a folder in it does (a folder of Cargo projects, which you [attach](#cargo-projects-attach-and-detach)). When you open a single Rust file, OxIDE opens the Cargo workspace the file belongs to, the same one the language server loads. To find it, OxIDE walks up from the file's folder looking for `Cargo.toml` files. It stops at the first manifest that declares `[workspace]`. If no manifest declares one, it takes the outermost folder with a `Cargo.toml`.

While the profile is active:

- the **Cargo** tool window is on the right-hand side;
- Cargo sync runs when the project opens, and again whenever a `Cargo.toml` changes;
- the language server runs Clippy after every save;
- the `target` folder is excluded from the project;
- `Cargo.toml` and `Cargo.lock` get Cargo's icons in the Project view and on editor tabs;
- with **File Nesting** on (the Project view's **Options ▸ Appearance**), `Cargo.lock` shows under the `Cargo.toml` beside it;
- the Project view's right-click menu has RustRover's **Rust ▸**: on a Rust file, **Reformat File with Rustfmt**, **Reformat Cargo Project with Rustfmt**, **Share in Playground** (the whole file; see [Share in Playground](#share-in-playground)) and **Rust REPL**; on a folder or a `Cargo.toml`, the project's reformat and the REPL;
- in each package (a folder with a `Cargo.toml`), `src` and `examples` are marked as source folders, and `tests` and `benches` as test source folders, in the [Project view](doc:project-view).

## The language server

The language server for `.rs` files gives you completion, diagnostics, hover, navigation, inlay hints, semantic highlighting and refactorings. OxIDE can run either of two, chosen in {{action:ide.settings}} under **Languages & Frameworks ▸ Rust ▸ Language Server ▸ Language server**. The server restarts when you change it.

| | **Rust Glancer** (the default) | **rust-analyzer** |
|---|---|---|
| Memory | Under 100 MB at rest for a realistic project (about 80 MB on a 350-package workspace): it keeps its index on disk, in the Cargo target folder's `rust_glancer` (`target/rust_glancer`, or under `CARGO_TARGET_DIR`) | Holds the whole project in memory: 1 to 2 GB on a mid-sized project, much more on a large one |
| Reopening | Its index is kept, so a project it has seen is ready almost at once | Analyzes the project again each time |
| Problems | Only the external linter's (Clippy, or `cargo check`), after each save; nothing as you type | Its own as you type (unresolved names, missing fields, inactive code…), and the external linter's after each save |
| Inlay hints | Variable and expression types, parameter names, and closing-brace labels; the **Inlay Hints** settings don't apply | Each kind on or off in the settings (below) |
| Context actions | Import an item, replace a qualified path with a `use`, implement missing trait members | About 150 assists: invert if, fill match arms, extract, inline, convert and more |
| Completeness | Younger and less complete: no macro expansion, build scripts aren't run, type inference and trait solving aren't finished, code under features that are off isn't faded, and new imports or impls in other files count once they're saved | Complete |
| Where it comes from | `rust-glancer` on your `PATH` or in `~/.cargo/bin` if you've installed it; otherwise OxIDE downloads Rust Glancer 0.5.3 from its GitHub release once, asking first, and checks it against the SHA-256 it expects | The `rust-analyzer` rustup installs (`rustup component add rust-analyzer`), found on your `PATH` |

Both need the standard library's source to analyze it: `rustup component add rust-src`.

Each Rust file is served by the server for its Cargo workspace, found in the same way as the project root described above. OxIDE uses your login shell's `PATH` and also looks in the usual install folders, including `~/.cargo/bin`, even when you start OxIDE from the Dock or the Finder.

To run a particular build of either, set **Rust Glancer executable** or **rust-analyzer executable**, under the same **Language Server** heading, to a program name on the `PATH` or to a full path.

With Rust Glancer, **Expand Macro Recursively** and **External Documentation** ({{keys:editor.externalDocumentation}}) aren't available: they're rust-analyzer's own requests, and the language server says it couldn't answer. The inlay hint settings below, and those under **Other server settings OxIDE applies**, are rust-analyzer's: Rust Glancer shows its own hints. Rust Glancer reports no problems of its own: what the [Inspections](#inspections) list calls rust-analyzer's don't appear, and the external linter's come after each save. That's Rust Glancer's choice too: checking runs your project's build scripts and procedural macros, so it only checks when asked, and OxIDE asks after a save (in a project you've trusted).

### Inlay hints

rust-analyzer's inlay hints follow RustRover's defaults: type hints, parameter name hints and method chain hints are on, and closing-brace hints (a `// fn name` label after a long block) are off. You can turn each one off in **Settings ▸ Languages & Frameworks ▸ Rust**, under **Inlay Hints**:

| Setting | What it shows |
|---|---|
| **Type hints** | the inferred types of `let` bindings and similar |
| **Parameter name hints** | parameter names at call sites |
| **Method chain hints** | the type of each step in a method chain |
| **Closure return type hints** | a closure's return type: Never, With a block body, or Always (Never at first) |
| **Elided lifetime hints** | the lifetimes Rust fills in: Never, Skip trivial ones, or Always (Never at first) |
| **Reborrow and adjustment hints** | the implicit `&*`, derefs and coercions in an expression: Never, Reborrows only, or Always (Never at first) |
| **Binding mode hints** | `ref` and `&` on bindings that matching makes references (off at first) |
| **Closure capture hints** | what each closure captures, and how (off at first) |
| **Enum discriminant hints** | enum variants' values: Never, Fieldless enums, or Always (Never at first) |
| **Implicit drop hints** | where values are dropped without a `drop` call (off at first) |

### Other server settings OxIDE applies

With rust-analyzer, OxIDE also configures it in these ways:

- it primes the cache when the project opens;
- its experimental diagnostics are off;
- workspace symbol search covers every symbol, functions as well as types, so the Symbols tab of [Search Everywhere](doc:search-everywhere) finds functions too.

### Context actions, Surround With and Unwrap

{{action:editor.showIntentionActions}} lists the language server's actions: rust-analyzer's assists (invert if, imports, missing match arms, extract and many more), or Rust Glancer's code actions. {{action:editor.surroundWith}} puts the selected lines in an if, if/else, while, for, loop, block or `unsafe` block; {{action:editor.unwrap}} removes an if, else, loop or `unsafe` block around the caret, keeping its contents.

![Completion in Rust from rust-analyzer: a type's methods with their signatures, its traits' methods, postfix templates, and the methods the service's type has, with their signatures](screenshot:rust-completion)

## Inspections

Rust's problems are [inspections](doc:inspections) you can turn off, re-rank and suppress in **Settings ▸ Editor ▸ Inspections**. Under **Rust** the list shows:

- **Compiler** ▸ **Compiler errors**: every error with an error code (`E0308`…), as one inspection;
- **rust-analyzer**: its own diagnostics (unresolved names, missing fields, inactive code…), with rust-analyzer as the language server;
- **Lints**: rustc's lints by their groups (Unused, Future incompatible, Rust 2024 compatibility…);
- **Clippy**: Clippy's lints by their groups (Style, Complexity, Perf, Correctness, Suspicious, Pedantic, Restriction, Nursery, Cargo).

A lint shows at the level the compiler or Clippy reports (your `#![deny(…)]` makes it an error) until you choose a severity. Lints allowed by default start off; with Clippy as the external linter, turn one on (a pedantic lint, say) and Clippy is run with `-W lint`, and turn one off and it's run with `-A lint`. With Cargo Check, the profile only hides what you turn off: `cargo check` takes no lint flags, so lints off by default stay unreported.

{{action:editor.showIntentionActions}} on a lint's problem offers **Suppress for statement**, **Suppress for function** (or impl, trait, item), **Suppress for module** inside an inline `mod`, and **Suppress for file**: `#[allow(lint)]` above the statement or item (above its attributes), or `#![allow(lint)]` after the file's leading comments and inner attributes. Any problem, a lint or not, can also be suppressed with a `// noinspection` comment.

## Cargo.toml and crates.io

In a `Cargo.toml`, OxIDE knows your dependencies the way RustRover does. It asks crates.io (the sparse index for versions and features, the crates.io search for names) in the background, a few requests at a time, and keeps the answers for an hour in OxIDE's data folder, so the first lookup of a crate can take a moment. Offline, the answers kept from before are used, however old. Names that can't be a crate's (letters outside ASCII, spaces) aren't looked up.

### Completion

Completion ({{action:editor.completeCode}}, or as you type) offers:

- **Crate names** in `[dependencies]`, `[dev-dependencies]`, `[build-dependencies]`, `[target.….dependencies]` and `[workspace.dependencies]`: the crates crates.io finds for what you've typed, with their newest version and description. On a new line, picking one writes `name = "version"`.
- **Versions** inside a dependency's version string: newest first, yanked versions last.
- **Features** inside a dependency's `features = [...]`: those of the version its requirement picks (or, for a path dependency, those its own manifest declares), leaving out the ones already listed.
- **Paths** inside `path = "…"`: folders, the ones holding a crate first.
- **Feature values** in `[features]`: the package's other features, `dep:name` for optional dependencies and `name/` for a dependency's features (then that dependency's features after the `/`).

### Version hints

Beside each crates.io dependency, a hint shows the version Cargo.lock locks, such as `1.0.229`, followed by `(latest 1.0.230)` when crates.io has a newer one. A dependency not in Cargo.lock yet shows `latest …`.

### Inspections

These are inspections under **Rust ▸ Cargo.toml** in **Settings ▸ Editor ▸ Inspections**, each with a fix at {{action:editor.showIntentionActions}}:

| Inspection | Severity | Finds | Fix |
|---|---|---|---|
| **Unknown crate** | Error | A dependency crates.io has no crate of that name for | **Change to '…'**, for the closest names the search finds |
| **No matching version** | Error | A version requirement no published version meets, or one Cargo can't read | **Change to** the newest version |
| **Outdated dependency** | Weak warning | A requirement that doesn't allow the newest version | **Update to** the newest version |
| **Unknown feature** | Error | A feature the dependency's version doesn't have, or a `[features]` value naming no feature, optional dependency (`dep:`) or dependency (`name/`) | **Change to '…'**, the closest names |
| **Cyclic features** | Error | Features that turn each other on in a cycle | **Remove '…' from '…'**, the step that closes it |
| **Unused dependency** | Weak warning | A dependency no Rust file of the package names by the name its library goes by (`md-5`'s is `md5`, read from its own `Cargo.toml`); not checked: `-sys`, derive and macro crates, and dependencies whose sources Cargo hasn't downloaded yet | **Remove dependency** |

### Go to Declaration

{{action:editor.gotoDeclaration}} (or ⌘-click) on a path dependency opens its `Cargo.toml`; on a crates.io dependency, the `Cargo.toml` of the version Cargo.lock locks, in Cargo's downloaded sources; on a feature (in a dependency's `features`, or in `[features]`), the line declaring it, here or in the dependency's manifest.

### docs.rs

Beside each crates.io dependency, a documentation icon in the gutter opens the crate's documentation on docs.rs, at the version the line asks for (`serde = "1.0.200"` opens `docs.rs/serde/1.0.200`; a version that's a range or missing opens its latest).

### Crates not yet in your dependencies

In Rust code, crates.io helps too, as in RustRover:

- **Completion:** in a `use` item's first name (`use ser…`, `pub use ::ra…`) or after `extern crate`, the completion list shows, after the language server's own names, the crates crates.io finds for what you've typed that the package doesn't depend on yet, each with its newest version and description. Choosing one inserts its name (`serde_json` for `serde-json`) and adds `name = "version"` to the end of the package's `[dependencies]` (a new `[dependencies]` table if it has none). An open `Cargo.toml` is changed in its editor, so {{action:undo}} there takes it back.
- **On paste:** pasting Rust code that names crates the package doesn't depend on (its `use` items, paths such as `serde_json::to_string`) opens **Add Dependencies**, listing each that crates.io has, at its newest version, ticked; **OK** adds those ticked to `[dependencies]`. Names the file declares or imports, modules beside it, the standard library's crates and primitive types aren't asked about. **Offer to add crate dependencies on paste** in Settings ▸ Languages & Frameworks ▸ Rust ▸ Cargo turns it off.


![Completion of a dependency's versions in Cargo.toml, from crates.io, newest first, with the latest beside the line](screenshot:cargo-toml-versions)

## The Rustfmt tab in Problems

The [Problems](doc:problems) tool window has a **Rustfmt** tab, as RustRover's has. Showing it runs `cargo fmt --all --check` in the project (with the extra rustfmt arguments from Settings ▸ Editor ▸ Code Style ▸ Rust, the project's toolchain and environment variables) and lists, by file, each place rustfmt would change, with how many lines, as a warning, and anything rustfmt couldn't format (a line it can't fit within `max_width`, say) as an error. It runs again after you save files while the tab shows. {{action:cargo.fmt}} formats them all.

## Clippy on save: the external linter

After every save, autosaves included, the language server runs the **external linter**, `cargo clippy`, over the workspace (Rust Glancer as `cargo clippy --workspace`, with the arguments and environment you give it). Its warnings and errors appear in the editor and in the [Problems](doc:problems) tool window, and they stay attached to the right code while you keep editing. The check's progress shows among the background tasks.

To change it, open **Settings ▸ Languages & Frameworks ▸ Rust ▸ External Linters** (RustRover's page):

| Setting | Default | What it does |
|---|---|---|
| **External tool** | Clippy | **Clippy** (`cargo clippy`) or **Cargo Check** (`cargo check`) |
| **Additional arguments** | none | Passed to the tool after its own: `--all-features`, or after `--` the compiler's, such as `-- -W clippy::pedantic` |
| **Channel** | Default | The toolchain it runs with (`RUSTUP_TOOLCHAIN`): Default (the project's), Stable, Beta, Nightly or Dev |
| **Environment variables** | none | `NAME=value` pairs, separated by spaces or semicolons |
| **Run external linter on the fly** | on | Runs it after every save |

They all apply per project. The status bar shows the linter (**Clippy**, or **Clippy (off)** when it doesn't run on the fly); click it to switch to Cargo Check or back, or to turn running on the fly on or off.

With Clippy, the [inspection profile](doc:inspections) adds to the arguments: a lint that's off by default but turned on there (a pedantic or restriction lint) is passed as `-W lint`, and one that's on by default but turned off as `-A lint` (a profile's settings in scopes can't be said on a command line: only its setting for everywhere counts). Cargo Check gets none: `cargo check` has no place for them.

### A borrow's lifetime

When the check finds a borrow error (``cannot borrow `v` as mutable because it is also borrowed as immutable``, ``borrowed value does not live long enough``, a use after a move), put the caret on the error, or on any place it names, to see the borrow's lifetime: where it's borrowed, where the conflicting borrow or move is (outlined), and where it's used later, each with the compiler's note at the end of its line, and a bracket in the margin spanning them. See [a problem's related places](doc:problems#a-problems-related-places).

## The Cargo tool window

The Cargo tool window is on the right-hand side of the window. Open it from its button on the right-hand stripe, from **View ▸ Tool Windows ▸ Cargo**, or with {{action:toolwindow.cargo}}. It works like RustRover's Cargo window and shows your workspace as a tree:

- each **package** in the workspace, sorted by name, with its version on the right;
- under each package, its **targets**, each with an icon and a label for its kind: binary, library, test, bench, example, proc macro or build script;
- then a **Dependencies** folder, with the number of dependencies on the right. Normal dependencies come first, then build dependencies, then dev dependencies, each group sorted by name. Each dependency shows the version `Cargo.lock` resolved it to, or its version requirement if the lock file doesn't say. A path dependency shows `path`. A build, dev or optional dependency is labeled as such, for example `^1 · dev` or `2.0.1 · build, optional`.

![The Cargo tool window: the package, its binary and its dependencies with their versions](screenshot:cargo-window)

The window shows "Syncing…" until the first sync finishes. If the sync fails, the window shows why. With several [Cargo projects](#cargo-projects-attach-and-detach), each is a node with its packages under it (a project whose sync failed says why on its row).

## Cargo projects: attach and detach

A project's Cargo projects are its own `Cargo.toml` and those you attach, as in RustRover. Attach one that isn't found on its own (in a folder of the project, or outside the workspace):

- right-click its `Cargo.toml` in the Project view and choose **Attach Cargo Project**;
- click **Attach Cargo Project** (+) in the Cargo window's header and choose a `Cargo.toml`;
- or, in a Rust file that's in no attached Cargo project, click **Attach Cargo.toml** in the banner over the editor (it attaches the nearest `Cargo.toml` above the file, or asks for one).

To detach one, select it in the Cargo window and click **Detach Cargo Project** (−), or right-click its row and choose **Detach Cargo Project**. The project's own can be detached too. Each Cargo project syncs with its own `cargo metadata`, as a step of the sync. They're kept per project in **Settings ▸ Languages & Frameworks ▸ Rust ▸ Cargo ▸ Attached Cargo projects** and **Detached Cargo projects** (manifests relative to the project, separated by `;`).

A Rust file that isn't declared in its module (no `mod name;` in the module above it) gets a banner too: **Attach file to …** adds `mod name;` to that module, as RustRover's.

### Running targets and opening files

Double-click a target, or select it and press Enter, to run it, as RustRover does. Each runs as a temporary Cargo configuration, selected in the title bar:

| Target | Runs | Configuration |
|---|---|---|
| binary | `cargo run --package P --bin B` | Run *B* |
| example | `cargo run --package P --example E` | Run *E* |
| test | `cargo test --package P --test T` | Test *T* |
| bench | `cargo bench --package P --bench B` | Bench *B* |
| library, proc macro | `cargo build --package P --lib` | Build *name* |

| Do this | To open |
|---|---|
| Hold ⌘ and double-click a target (or press ⌘Enter) | the target's source file (for example `src/main.rs`); a build script's opens without ⌘ |
| Select a package and press Enter | the package's `Cargo.toml` (double-clicking a package expands or collapses it) |
| Select a path dependency and press Enter | that dependency's `Cargo.toml` |

Right-click a target for its menu: **Run '…'**, **Debug '…'** (for binaries, examples, tests and benches; a library only builds), **Modify Run Configuration…** (opens Edit Configurations on the configuration the target would run as) and **Jump to Source**.

### Filtering packages and targets

Type in the **Filter packages and targets** field at the top to narrow the tree. Matching ignores case and finds the text anywhere in a name:

- a package whose name matches is shown with all its targets and dependencies;
- otherwise, a package stays only if some of its targets or dependencies match, and only the matching ones are shown;
- matching characters are highlighted.

The whole tree expands while you filter. When you clear the filter, the packages that were open before you started filtering open again. "Nothing matches" means no names match the filter.

### Header buttons

| Button | What it does |
|---|---|
| **Sync Cargo Project** | Runs Cargo sync again |
| **Execute Cargo Command** | Opens Run Anything with `cargo ` typed: pick one of Cargo's commands or the workspace's targets, or type any Cargo command line and press Enter (see below) |
| **Reformat Cargo Project with Rustfmt** | Runs `cargo fmt` (see [Formatting with rustfmt](doc:profile-rust#formatting-with-rustfmt)) |
| **Run External Linter** | Runs the external linter (`cargo clippy --workspace --all-targets`, or `cargo check`, with the profile chosen and the External Linters page's arguments, channel and environment) now, its warnings and errors in the Build window's Build Output tab, each under its file, as a build's are |
| **Toggle Offline Mode** | Turns Cargo's offline mode on or off (see [Rust and Cargo settings](#rust-and-cargo-settings)); the status bar says which |
| **Toggle External Linter on the Fly** | Turns **Run external linter on the fly** on or off (see [Clippy on save](#clippy-on-save-the-external-linter)) |
| **Expand All** ({{keys:tree.expandAll}}) | Expands every node |
| **Collapse All** ({{keys:tree.collapseAll}}) | Collapses every node |

The header also has the usual Options and Hide buttons; see [Tool windows](doc:tool-windows).

### Cargo commands in Run Anything

Run Anything ({{action:ide.runAnything}}, or press Control twice) suggests Cargo's commands (`cargo build`, `cargo check`, `cargo clippy`, `cargo run`, `cargo test`…) and, once the project has synced, each member's targets (`cargo run --package P --bin B`, `cargo test --package P --test T`…) and tests (`cargo test --package P`). A line starting with `cargo`, chosen or typed, runs as a temporary Cargo configuration named for it, so its options, profile and steps before launch apply. Shift+Enter debugs it instead.

As you type, Run Anything completes the line as RustRover does: after `cargo`, Cargo's commands; after a command, its options not given yet (`cargo run --` lists `--bin`, `--release`, `--features`…); after an option that takes a value, the workspace's values for it: `--bin`, `--example`, `--test` and `--bench` list those targets, `--package` the packages, `--manifest-path` their manifests and `--target` the target triples. Nothing is completed after `--`, where the program's own arguments start.

## Cargo sync

Cargo sync reads your workspace's structure with Cargo and fills the Cargo tool window. Like RustRover's **Refresh Cargo Project**, it runs:

- when the project opens;
- when a `Cargo.toml` changes outside OxIDE (a pull, a checkout, another app). Changes to `Cargo.lock` alone don't trigger it, because syncing itself writes that file;
- when you click **Load Cargo Changes** ({{action:ide.loadBuildChanges}}), the floating button a `Cargo.toml` editor shows once you've edited it;
- when you choose {{action:cargo.sync}}, either from the Cargo window's header or with [Find Action](doc:search-everywhere).

A sync has two steps: **Getting toolchain version** (`cargo --version`) and **Updating workspace info** (`cargo metadata`). Both run in the background and never hold up typing. Their commands, output and timings appear in the **Sync** tab of the **Build** tool window ({{action:toolwindow.build}}), not in the status bar. When a sync ends, the Build window reports how many packages the workspace has, or why the sync failed. That tab's Rerun button syncs again, and its Stop button stops a sync that is still running. Starting a new sync stops any sync already running.

If Cargo can't be run at all, for example because it isn't on your `PATH`, the sync fails with "can't run cargo" and the Cargo window shows the error.

Which changes sync by themselves is **Settings ▸ Build, Execution, Deployment ▸ Build Tools ▸ Reload project after changes in the build scripts**: **External changes** (the default, as RustRover's), **Any changes** (your saves too) or **Never** (always the button). See [When build files change](doc:languages-and-profiles#when-build-files-change). Syncs at startup and on demand still run.

## Running from the gutter

Rust files show a green ▶ in the gutter next to things you can run:

- a top-level `fn main` in a binary (`src/main.rs`, `src/bin/…`) or an example (`examples/…`);
- each test function: any function with an attribute containing `test`, such as `#[test]` or `#[tokio::test]`;
- each inline `mod` that holds tests, which runs every test in it;
- each code example in a library's doc comments (`///` or `//!`, `/** */` or `/*! */` blocks, and `#[doc = "…"]` or `#![doc = "…"]` attributes), on its opening ```` ``` ````: a doctest. Blocks marked `ignore`, `text` or another language aren't tests and have none.

Click a ▶ to open a menu with **Run '…'** and **Debug '…'**. Choosing one creates a temporary **Cargo** run configuration and runs it. OxIDE works out the Cargo command from where the file sits in its package (its library, a binary, an integration test in `tests/`, or an example) and from its module path:

| ▶ on | Configuration name | Cargo arguments |
|---|---|---|
| `fn main` in a binary | Run *bin* | `run --package P --bin B` |
| `fn main` in an example | Run *example* | `run --package P --example E` |
| a test | Test *name* | `test --package P --lib` (or `--bin B`, `--test T`) `-- path::to::name --exact` |
| a test module | Tests in *path* | `test --package P --lib` (or `--bin B`, `--test T`) `-- path::to::module` |
| a doc example | Doctest *item* (line *N*) | `test --doc --package P -- path::to::item` |

A doc example's run is filtered by its item's path, as rustdoc splits its test arguments at spaces and can't take the whole name: an item with several examples runs them all, each its own row in the test runner, under its file. Its result marks only its own ▶. Doctests can't be debugged (rustdoc builds and runs them itself); their Build step builds the library. Run Anything suggests `cargo test --doc --package P` for each library, to run them all.

{{action:run.runContext}} and {{action:debug.debugContext}} run or debug the ▶ at or above the caret. See [Run configurations](doc:run-configurations).

## Running tests from the Project view

Right-click a Rust file that has tests, several of them, or a folder below, in the [Project view](doc:project-view) and choose **Run '…'** or **Debug '…'** (or select it and press {{action:run.runContext}}). As in RustRover:

| Selected | Configuration name | Cargo arguments |
|---|---|---|
| a module's file (`src/routes/mod.rs`) | Test *module* | `test --package P --lib -- routes` |
| a target's own file (`src/lib.rs`, `tests/api.rs`) | Test *target* | `test --package P --lib` (or `--test api`) |
| several files with tests, in one package | Test multiple selected files | `test --package P` and each file's target (`--lib --test api`): all of their targets' tests |
| the `tests` folder, or a folder in it | Tests in '*folder*' | `test --package P --test A --test B…`, each test target in it |
| the project's folder (its workspace's, or its package's when it has no workspace) | All Tests | `test`, in that folder |
| a workspace member's folder | Tests in '*folder*' | `test --package P`, in the workspace's folder |

`src` and other folders don't offer one. Files from different packages don't either, as in RustRover.

Debugging needs a single test binary: a configuration that builds several (a `tests` folder with several test targets, files from several targets) stops with RustRover's message, "More than one artifact was produced. Please specify `--bin`, `--lib`, `--test` or `--example` flag explicitly."

## Axum endpoints

In a project that uses [Axum](https://github.com/tokio-rs/axum), OxIDE reads the code that builds its `Router` and finds its endpoints, as RustRover does:

- **Routes:** each `.route("/path", get(handler).post(other))` is an endpoint per method (`routing::get`, `any`, and `on(MethodFilter::PUT, h)` too). `.nest("/prefix", module::router())` puts another function's routes under the prefix, and `.merge(other())` adds them as they are.
- **Handlers:** each method's handler function and where it's declared (a closure's route line); its query parameters come from a `Query<T>` argument's struct fields.
- **The address:** `SocketAddr::from(([127, 0, 0, 1], 3000))` or a `"0.0.0.0:3000"` the code binds gives `http://localhost:3000`.

Then:

- the **Endpoints** tool window lists them (see [Endpoints](doc:tool-windows#endpoints));
- a handler has an **endpoint mark** in the gutter, which shows it in the Endpoints window;
- a nested route's path has an **inlay hint** with its whole path (`"/{id}"` ▸ `/todos/{id}`);
- in an [HTTP request file](doc:http-client#endpoints), a request's URL **completes** from the endpoints and their query parameters, and **Go to Declaration** on it goes to the handler.

## Diagrams

{{action:ide.showDiagram}} offers two diagrams of a Cargo project (see [Diagrams](doc:diagrams)), from its last sync:

- **Package Dependencies:** the workspace's packages and what each depends on: another member, or a crate from elsewhere with the version `Cargo.lock` gives it. Dev and build dependencies are dotted and labeled (`dev`, `build`, `optional`), shown when the setting says. The package of the active file has a thick border, and each package links to its `Cargo.toml`.
- **Modules of a package:** the modules of the package you're in (its library, else its binary), read from its files: each `mod name;` (in `name.rs`, `name/mod.rs` or its `#[path]`) and each `mod name { … }`, joined to its parent, with an arrow to each module of the crate it uses (`use crate::…`, `super::…`, or such a path in code). `#[cfg(test)]` modules show only with dependencies for tests. The module of the active file has a thick border, and each links to its file. Modules a macro makes aren't seen.

## The Rust REPL

**Tools ▸ Open REPL** ({{action:ide.openRepl}}) starts the Rust REPL, [evcxr](https://github.com/evcxr/evcxr), in a Terminal tab named **Rust REPL**, in the project's folder. Type Rust there and press Enter to run it; `:help` lists evcxr's own commands. When the project's crate has a library (`src/lib.rs`), it's added first (`:dep your-crate = { path = "…" }`), so `use your_crate::…` works.

{{action:ide.sendToRepl}} (**Tools ▸ Send Selection to REPL**) sends the selected code, or the caret's line when nothing is selected, to the REPL and runs it, starting the REPL first if it isn't running.

evcxr isn't part of Rust: if it isn't installed, the Terminal offers to install it (`cargo install evcxr_repl`, which takes a few minutes) and waits for you to press Enter; close the tab to leave it.

## Share in Playground

**Share in Playground** (in a `.rs` file, through {{action:ide.findAction}}) posts the selection, or the whole file when nothing is selected, to the [Rust Playground](https://play.rust-lang.org), which keeps it as a public GitHub gist. OxIDE always asks first, showing what will be posted and where; nothing is sent until you choose **Share**. The Playground's link is then copied to the clipboard and shown in a notification, with a link to open it. Anyone with the link can see the code.

## Cargo in the Terminal

The [Terminal](doc:terminal#command-completion)'s command completion knows `cargo` and `rustup`: their subcommands (`cargo build`, `cargo test`, `rustup update`…) with what each does, and, after `-`, their options (`--release`, `--package`, `--features`, `--workspace`…). This works in any project, Cargo or not.

## The Cargo run configuration

**Cargo** is the Rust language's run configuration type. Create or edit Cargo configurations in {{action:run.editConfigurations}}. A Cargo configuration has these fields:

| Field | Default | What it is |
|---|---|---|
| **Command** | `cargo` | The program to run |
| **Arguments** | `run` | Cargo's arguments, for example `run --bin app` or `test -p core` |
| **Working directory** | the project root | A folder relative to the project; leave it empty for the project root |
| **Channel** | Default | The toolchain to run with: Stable, Beta, Nightly or Dev run `cargo +nightly …` and so on; Default uses the project's (`rust-toolchain.toml`, else rustup's default) |
| **Backtrace** | Short | `RUST_BACKTRACE` for the program: Short (`short`), Full (`full`) or No (`0`). A value in the environment variables wins |
| **Implicitly add required features if possible** | on | Adds the `required-features` of the targets the command names (`--bin tool`, `--example demo`, `--lib`…) as `--features=…`, from the last Cargo sync. In a workspace, the package is the one `--package` names (run from the workspace's folder, `--package NAME` becomes `--manifest-path` to its `Cargo.toml`, as in RustRover), or the one whose folder the command runs in |
| **Use all features in tests** | off | Adds `--all-features` to `test` and `bench` commands |
| **Emulate terminal in output console** | off | Runs the program on a pseudo-terminal and shows it in a terminal emulator in its Run tab, so programs that draw on the terminal (progress bars, colors that need a terminal, full-screen programs) work. What you type goes straight to the program. Tests always run in the console, so their results can be read |
| **Run with root privileges** | off | Runs the program as root: Cargo builds it as you, then runs it through macOS's password prompt (Linux: `pkexec`). For a command other than `run` (`install`, say), Cargo itself runs as root. Tests don't (as in RustRover). macOS shows the program's output when it ends. On Windows it's **Run with Administrator privileges**, not available yet |
| **Show test results in the test runner** | on | Tests report to the [test runner](#tests-and-the-test-runner) through libtest's JSON output. Off, `cargo test` runs as it is (no `RUSTC_BOOTSTRAP`), its output in the console |
| **Redirect input from** | none | A file the program reads as its standard input (relative paths are in the working directory), instead of what you type in the Run window |

Like every run configuration, a Cargo configuration can also set environment variables and can be stored as a project file. See [Run configurations](doc:run-configurations) and the [run configuration types reference](doc:reference-run-types).

Before a Cargo configuration launches, OxIDE builds what it runs (its **Before launch** list starts with **Build**; see [Run configurations](doc:run-configurations#before-launch)), so compile errors show in the Build window rather than in the Run window.

### The Cargo profile

The status bar shows the Cargo profile, **Profile: dev** at first: RustRover's profile switcher. Click it to choose `dev`, `release` or one of the workspace's own profiles (each `[profile.NAME]` in its `Cargo.toml`). Every Cargo command that builds (`build`, `run`, `test`, `bench`, `check`, `clippy`, `doc`, `rustc`), and Build Project, then uses it: `release` adds `--release`, another profile `--profile NAME`, and `dev` adds nothing. A configuration whose arguments already name a profile (`--release`, `--profile`) keeps its own. The choice is kept with the project (**Profile** in **Settings ▸ Languages & Frameworks ▸ Rust ▸ Cargo**).

### Building with Cargo

The Build menu's commands run Cargo, as RustRover's do:

- **Build Project** ({{action:build.buildProject}}) runs `cargo build --workspace --all-targets`: every member, its tests, examples and benches too.
- **Build Selected Configuration**, and a configuration's **Build** step, build what its arguments run: `run` becomes `build` with the same options, `test` becomes `test --no-run` and `bench` becomes `bench --no-run`; `build`, `check` and `clippy` run as they are. Anything after `--` (the program's arguments) is left out. Other commands, such as `fmt`, don't build.

Cargo reports in JSON (`--message-format=json-diagnostic-rendered-ansi`), so the Build Output tab lists each error and warning under its file, with rustc's own text, in color, on the right. Where rustc suggests a change ("help: consider borrowing here", "a local variable with a similar name exists"), **Apply Fix** makes it.

### Detected Cargo configurations

When a project opens, and each time you open the Run/Debug Configurations dialog, OxIDE suggests configurations from your workspace:

- **cargo run *bin*** for each binary of each workspace member (`run -p P --bin B`);
- **All Tests**: every member's tests (`test --workspace`);
- **cargo test *package*** for each member (`test -p P`), sorted by package name.

Detected configurations are listed first and aren't saved. If you edit one, it becomes your own saved configuration.

## Tests and the test runner

When a Cargo configuration's arguments start with `test` (or `t`), its results go to the [test runner](doc:tests) in the Run tool window. You get a tree of modules and tests that shows each test passing, failing or being ignored, along with its time and its own output. To make this work, OxIDE asks libtest for its JSON output, the way RustRover does, and sets `RUSTC_BOOTSTRAP=1` so that stable toolchains accept the option. If your arguments already choose a `--format`, OxIDE leaves them as they are and reads the plain `test name ... ok` lines instead. To run tests without `RUSTC_BOOTSTRAP`, turn off the configuration's **Show test results in the test runner**: they then run as plain `cargo test`, their output in the console.

### wasm-pack

The **wasm-pack** configuration type runs `wasm-pack` in a crate's folder, as RustRover's: **Command** (`build`, `test`, `pack` or `publish`), **Arguments** (such as `--target web`) and **Working directory** (the crate's folder, which needs a `Cargo.toml`). Install wasm-pack first (`cargo install wasm-pack`).

When you run or debug some of a configuration's tests from the test runner, OxIDE runs exactly those tests, by their full module paths.

### cargo-nextest

To run tests with [cargo-nextest](https://nexte.st) instead, as RustRover can, set **Test runner** to **cargo-nextest** in **Settings ▸ Languages & Frameworks ▸ Rust ▸ Cargo** (kept with the project). Nextest must be installed (`cargo install cargo-nextest`); if it isn't, the run stops with Cargo's "no such command" and the test runner says the test framework quit unexpectedly. A Cargo configuration whose arguments start with `test` then runs `cargo nextest run` with the same packages, targets, features and filters (`--exact` too), the profile as `--cargo-profile`, `--no-fail-fast` so every test runs, and nextest's libtest-compatible JSON (`--message-format libtest-json-plus`, with `NEXTEST_EXPERIMENTAL_LIBTEST_JSON=1`), so the test runner, the gutter's marks, Rerun Failed Tests and the failed line work as with Cargo's. Doctests (`--doc`) still run with `cargo test`, as nextest can't run them, and so do debugging and the Build step.

When a test panics, OxIDE reads where (`panicked at src/lib.rs:39:9`) and underlines the failing call on that line (`assert_eq` of `assert_eq!(…)`) in the editor with the panic's message ([the failed line](doc:tests#the-failed-line-in-the-editor)). When the panic happened outside the test (in a helper, a dependency or the standard library, as with an `unwrap` deep in a library), OxIDE reads the panic's backtrace (the configuration's **Backtrace** option, Short by default, sets `RUST_BACKTRACE`) and marks the test's own frame: the call in the test that led to the panic. Its **Debug '…'** quick fix puts a breakpoint at the backtrace's first frame in your project. With **Backtrace** set to **No**, only the panic's own place is known.

A doctest's panic is placed in its example: rustdoc reports the line in the program it makes of the example (adding `#![allow(unused)]`, the crate's `extern crate` when the example names it, and `fn main() {` unless it has one), and OxIDE counts back to the example's line in the doc comment. From edition 2024, rustdoc merges a crate's doctests into one program it deletes after the run; for those, OxIDE asks rustdoc to keep it (`RUSTDOCFLAGS=-Zunstable-options --persist-doctests` in a temporary folder, for test runs that include doctests in an edition 2024 package) and finds the example in it. If you set rustdoc flags yourself (`RUSTDOCFLAGS`, or `rustdocflags` in a Cargo config), OxIDE leaves them alone, and a merged doctest's failure isn't marked in the editor.

For a failed `assert_eq!`, the test's output shows its message, `Expected :` and `Actual   :`, and a **&lt;Click to see difference&gt;** link, as in RustRover. For an `assert_eq!` that fails, **View Difference** compares its two values: `right` as **Expected** and `left` as **Actual**, as RustRover has them. Values with brackets are laid out as `{:#?}` would print them, a field or element a line, so the diff points at the one that differs.

## Debugging Rust with lldb-dap

Rust programs are debugged with LLVM's **lldb-dap**. Choose **Debug** from a ▶, or debug a Cargo configuration with {{action:debug.debug}}. OxIDE first builds what the configuration's command would run:

- `run` becomes `cargo build` with the same options;
- `test` becomes `cargo test --no-run`, and the test is started with `--nocapture`.

OxIDE then launches the built executable under the debugger. Any arguments after `--` in the configuration go to the program. Cargo's build output appears in the Debug console. Configurations whose command isn't `run` or `test` can't be debugged, because they don't produce a program.

So that values display as Rust (`vec![1, 2]` rather than raw pointers), OxIDE loads the Rust pretty-printers from the toolchain that `rustc` resolves to in the working directory. A `rust-toolchain.toml` is respected, the same way `rust-lldb` does it.

### Break on panic

The debugger stops when the program panics, as RustRover's **Break on panic** does: in the standard library's `rust_panic`, after the panic's message has been printed, so the Frames list shows where the panic came from (a frame or two below the standard library's). It's on unless you turn it off, with **Break on panic** in **Settings ▸ Build, Execution, Deployment ▸ Debugger ▸ Rust**, as in RustRover; turning it off or on applies at once to a session that's running.

### Code coverage

**Run with Coverage** on a Cargo `run` or `test` configuration (or a nextest run) measures it with [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov) (`cargo llvm-cov run|test … --lcov`), which builds your code instrumented by LLVM's source-based coverage; see [Code coverage](doc:coverage). It needs two tools, both in Rust's card in **Settings ▸ Components**: **cargo-llvm-cov** (downloaded from its releases, checked against the checksum it publishes) and rustup's **llvm-tools-preview** (installed with `rustup component add llvm-tools-preview` for your default toolchain); **Install All** installs both, in that order. Copies you installed yourself (`cargo install cargo-llvm-cov`) are used too. Until both are there, Run with Coverage says which is missing. Configurations with a custom Cargo command or running with root privileges can't be measured.

### The LLDB console

The Debug window's **LLDB** tab is lldb's own console, as RustRover's: type an lldb command (`frame variable`, `bt`, `memory read …`) or an expression and press Enter; Tab completes. See [The debugger's console](doc:debugger#the-debuggers-console).

### Do not step into the standard library

With **Do not step into stdlib (std, core, alloc)** on (**Settings ▸ Build, Execution, Deployment ▸ Debugger ▸ Rust**, under Stepping; off by default, as in RustRover), {{action:debug.stepInto}} goes past the standard library's functions (`std::`, `core::`, `alloc::`) instead of into them, as intellij-rust's stepping filter does (lldb's `step-avoid-regexp`). It applies to sessions started after you change it. Code of yours that the standard library calls back (a closure given to `map`, for example) is still stepped into.

**Settings ▸ Build, Execution, Deployment ▸ Debugger ▸ Rust ▸ Debugger** chooses the debugger, as RustRover's does:

- **LLDB (lldb-dap)**, the default. To use a different lldb-dap, set **LLDB (lldb-dap)**: a program name or a full path. On macOS, Xcode's lldb-dap is found first.
- **GDB**, in its DAP mode (`gdb -i dap`, GDB 14 or later); set **GDB** to its name or path. OxIDE loads the toolchain's Rust pretty-printers as `rust-gdb` does, and Do not step into stdlib becomes GDB's `skip`. The console tab is **GDB**, and Set Execution Point uses GDB's `tbreak` and `jump`. Force Step Into steps as Step Into does. GDB doesn't run on macOS on Apple silicon.

OxIDE doesn't install or bundle a debugger; install the one you choose.

**Type renderers** (under Data Views) decides how Rust values show in Variables, Watches and Evaluate: **Rust compiler's** loads the toolchain's pretty-printers (a `Vec`'s elements, a `String`'s text, an `Option`'s variant), and **None** shows values as the debugger sees them, their fields as stored. It applies to sessions started after you change it. RustRover's own bundled renderers aren't available; the compiler's cover the standard library's types. For breakpoints, stepping and the Debug window, see [The debugger](doc:debugger).

### Remote debugging

A **Remote Debug** run configuration (**Add New Configuration ▸ Remote Debug**, as CLion's and RustRover's) debugs a program running on another machine, or in a container, under a debug server: `gdbserver :1234 ./app`, `lldb-server gdbserver :1234 -- ./app`, or macOS's `debugserver :1234 ./app`. It only debugs; Run says so. Its fields:

- **'target remote' args**: where the server listens, `host:port` (`:1234` is this computer).
- **Symbol file**: the same program built with debug information, on this computer.
- **Remote platform** and **Sysroot** (LLDB): the remote machine's kind (Linux, Android, macOS) and a copy of its root here, where its shared libraries are found.
- **Path mappings**: where the program was built and where its sources are here, `remote=local`, separated by semicolons, so breakpoints and stepping find your files.

Debug it as any configuration: the debugger connects to the server, which has the program stopped before it starts, sets your breakpoints and lets it run. Stopping the session detaches; what happens to the program then is the server's to decide (gdbserver ends it unless started with `--multi`). With GDB, the sysroot isn't set (GDB's DAP mode takes no commands before it attaches).

## New Rust projects

{{action:ide.newProject}} offers RustRover's Rust templates. The first four write their files without running a tool:

| Template | Files |
|---|---|
| **Binary (application)** | `Cargo.toml`, `src/main.rs` (a "Hello, world!" `main`) and `.gitignore`, as `cargo new` |
| **Library** | `Cargo.toml`, `src/lib.rs` (an `add` function and a test) and `.gitignore`, as `cargo new --lib` |
| **Procedural Macro** | a `proc-macro = true` crate using `syn`, `quote` and `proc-macro2`, with a `#[derive(HelloMacro)]`, as RustRover's proc-macro template |
| **WebAssembly Lib** | a `cdylib` crate for wasm-pack: `wasm-bindgen`, a `greet` function, the panic hook (`src/utils.rs`) and a browser test (`tests/web.rs`), as the wasm-pack template |

**Custom template (cargo-generate)** makes the project from a [cargo-generate](https://github.com/cargo-generate/cargo-generate) template, as RustRover's custom templates do:

- **Template repository** is a Git repository's URL, or a folder on this computer.
- **Branch** (optional) is the repository's branch to use, and **Subfolder** (optional) the template's folder within it.
- **Values** (optional) answers the template's questions, `name=value` each, separated by spaces. Questions you don't answer take the template's defaults; cargo-generate fails, and the dialog says why, if one has no default.

OxIDE runs your `cargo generate` (it fetches the template over the network) into the project's folder, naming the package from the folder as the other templates do, and makes the Git repository itself if you asked for one. The dialog remembers what you typed for next time. Under the template it shows cargo-generate's version; if it isn't installed, **Install cargo-generate** runs `cargo install cargo-generate`.

Under the other templates, the dialog shows the toolchain it'll use, where it is, and whether the standard library's sources are installed. Without a toolchain, **Install Rustup** installs rustup and the stable toolchain there and then; without the standard library's sources, **Download via Rustup** installs them. The line says what's under way, and the toolchain shows once it's done (or why it failed).

The package name comes from the folder name: lower case, with other characters turned into `-`. For example, "My App" becomes `my-app`. The manifest uses edition 2024, and `.gitignore` ignores `/target`.

## New Rust files, modules and crates

The Project view's **New** menu (right-click a folder, or the header's +) has RustRover's three Rust items. Each asks for a name, with a choice under it (↑ and ↓ choose):

- **Rust File** makes `name.rs` in the folder and declares it in the folder's module: **Attach to module** adds `mod name;`, **Attach to module as public** adds `pub mod name;`, and **Don't attach to module** leaves it out. A path makes the modules between: `net/http/client` makes `net/mod.rs` and `net/http/mod.rs` where there are none, each declared in the one above. `name/mod` makes a folder's `mod.rs`.
- **Rust Module** makes a module: **Public file module** and **Private file module** make `name.rs`, **Public directory module with mod.rs** and **Private directory module with mod.rs** make `name/mod.rs`, declared `pub mod name;` or `mod name;`.
- **Cargo Crate** (while the Rust profile is active) makes a **Binary** or **Library** crate in the folder, written as `cargo new` would, and adds it to the workspace's `members` unless a pattern there (or `exclude`) covers it already, keeping the manifest's layout and comments. It inherits the workspace's edition when the workspace sets one.

The folder's module is the module file there: `mod.rs`, `lib.rs` or `main.rs`, or the file of the folder's name beside it (`net.rs` for `net/`). The declaration goes after the module's last `mod` declaration, or after its header: a license comment, doc comments and inner attributes, however many lines each takes. A module of that name already there, inline (`mod net { … }`) too, isn't declared again. A file whose module can't be found is made but not declared.

## Rust toolchain

**Settings ▸ Languages & Frameworks ▸ Rust ▸ Toolchain** shows the toolchain the project uses, as RustRover's Rust page does. It's there while the Cargo profile is on: finding the toolchain runs `rustc` and `rustup` in the project, which its `rust-toolchain.toml` chooses, so a project open in [Safe Mode](doc:project-security#safe-mode) doesn't show it until you trust it.

- **Toolchain**: rustup's own choice (the project's `rust-toolchain.toml`, else rustup's default), or one of the toolchains rustup has installed. A chosen one is the project's: Cargo, rustc and the language server run with it (`RUSTUP_TOOLCHAIN`), for syncs, builds, runs, tests and debugging.
- **Toolchain version** and **Toolchain location**: `rustc --version`, and where its `cargo` is; "N/A" when there's none.
- **Standard library**: where its sources are, or that they aren't installed.
- **Install Rustup** downloads rustup from rustup.rs and installs the stable toolchain; **Download via Rustup** installs the standard library's sources (`rustup component add rust-src`). Each runs in the Build window's **Toolchain** tab, and the page shows the new toolchain once it's done.

A Rust file's editor says so when there's no toolchain (**Set up toolchain** opens the page) or the standard library's sources are missing (**Download via Rustup**).

### Toolchain updates

Once each time OxIDE starts, it runs `rustup check` (which asks rustup's servers) and, when the project's toolchain has a newer release, says so over Rust files: "A newer Rust toolchain is available: stable 1.98.0 → 1.100.1". **Update** runs `rustup update` for it in the Build window's Toolchain tab; **Ignore** hides it until a newer release still. Turn the check off with **Check for toolchain updates** on the page; it doesn't run in offline mode.

### Ferrocene

A project with a `criticalup.toml` uses the [Ferrocene](https://ferrocene.dev) toolchain CriticalUp installed for it, as in RustRover: `criticalup which rustc` says where it is, the page shows its version and location, and Cargo and rustc are Ferrocene's for everything run for the project (its folder first on `PATH`). Install it with `criticalup install` first. When the standard library's sources aren't installed, the editor offers **Add rust-src to criticalup.toml**: it adds `rust-src` to the manifest's packages and runs `criticalup install` in the Build window.

## Formatting with rustfmt

Reformat Code ({{keys:editor.reformatCode}}), Reformat File and Reformat code on save all use rustfmt, with your project's `rustfmt.toml`, the package's edition and OxIDE's **Code Style** options for rustfmt. With rust-analyzer, it runs rustfmt for OxIDE; with Rust Glancer, OxIDE runs rustfmt itself, as Rust Glancer's own formatting leaves the Code Style options out. Either way it formats the whole file, as rustfmt does, even with a selection.

- **Settings ▸ Editor ▸ Code Style ▸ Rust** is RustRover's Rust code style page, as rustfmt's options: **Hard wrap at** (`max_width`), **Width heuristics**, **Function parameters**, **Use tab character**, **Indent**, **Line separator**, **Sort imports**, **Sort mod declarations**, **Field init shorthand**, **Try shorthand**, **Comma after a match arm's block**, **Merge derives** and **Explicit extern "C"**. Each says **As rustfmt.toml says** (or 0) until you set it; what you set is given to rustfmt as `--config` everywhere it formats, over the project's `rustfmt.toml`. The **Preview** at the top shows a sample formatted by your rustfmt with the page's values as you change them, and with the project's `rustfmt.toml`. Set them for all projects (**Global**) or for this one (**This project**), and copy between the two with the link beside the switch.
- **Additional arguments** in **Settings ▸ Languages & Frameworks ▸ Rust ▸ Rustfmt** are given to rustfmt each time too, for example `--unstable-features`.
- **Reformat Cargo Project with Rustfmt** ({{action:cargo.fmt}}, in Find Action) runs `cargo fmt --all` in the project, with those arguments, and shows its output in the Build tool window. Open files show the changes as they happen on disk.
- **Optimize Imports** ({{keys:editor.optimizeImports}}) removes unused imports, then rustfmt sorts the ones left when it reformats. With rust-analyzer it uses rust-analyzer's quick fix. With Rust Glancer, which has none, OxIDE removes the imports the compiler's `unused_imports` warnings mark, from the last check after a save: a name from its `{…}` list, a group left empty, a `use` left with nothing. So save first if you've changed the imports since; a warning that no longer matches the code is skipped.
- **Run rustfmt** before a commit: tick it in the Commit window's **Commit Options** (the gear), or turn on **Settings ▸ Version Control ▸ Commit ▸ Run rustfmt**. Each Rust file being committed is formatted with rustfmt, using its package's edition and the additional arguments. If rustfmt fails, OxIDE shows its message and asks whether to commit anyway. See [Commit checks](doc:git#commit-checks).

## Typing strings

Brackets and double quotes pair as they do in every language (see [the editor](doc:editor#typing-and-moving-the-caret)); single quotes don't, since they start lifetimes as often as characters. Rust's strings add three things:

- **Prefixes:** a `"` typed after `b`, `c`, `r`, `br` or `cr` pairs too, with a raw string's `#`s: typing `"` after `r#` gives `r#"…"#`.
- **Raw strings' `#`s:** a `#` typed between a raw string's `r` and its opening quote adds one after the closing quote as well, so `r"a"` becomes `r#"a"#`.
- **Enter in a string:** pressing Enter inside a string literal splits it with a line continuation: the line ends with `\` and the rest goes on the next line, a level in. Rust drops the line break and the next line's indent after a `\`, so the string's value doesn't change. In a raw string, Enter is an ordinary line break.

### Expand Macro and External Documentation

- **Expand Macro Recursively** (**View** menu) shows what the macro call at the caret expands to, fully expanded, as Rust in a popup. Put the caret on the macro's name (`info` in `tracing::info!(…)`). If there's no macro call there, the status bar says so.
- **External Documentation:** {{action:editor.externalDocumentation}} opens the docs.rs (or standard library) page for the item at the caret in your browser.

## Highlighting and doc comments

Rust files are highlighted with a tree-sitter grammar whose colors follow IntelliJ's. The language server's semantic highlighting is layered on top of the grammar's colors, so lifetimes, mutable variables, macros, attributes and similar items get their own colors. Code inside macro calls and `macro_rules!` is highlighted as Rust.

SQL in database queries is highlighted as SQL: the string given to sqlx's `query!`, `query_as!` (after the type), `query_scalar!` and their `_unchecked` forms, to its `query`, `query_as` and `query_scalar` functions, and to Diesel's `sql_query`, raw strings included.

Doc comments (`///`, `//!`, `/** */` and `/*! */`) are highlighted as Markdown, so bold, inline code, links and code blocks stand out. To show a doc comment formatted in place, use {{action:editor.toggleRenderedDoc}}. To render every doc comment in the file, use {{action:editor.toggleRenderedDocs}}. See [The editor](doc:editor).

The Rust language also provides sticky headers for items, control flow and closures; breadcrumbs and the Structure view with RustRover's symbol icons and visibility marks; folding for block comments, `use` groups and runs of line comments; and `//` and `/* */` for commenting lines out.

## Environment variables

The project's environment variables (**Settings ▸ Build, Execution, Deployment ▸ Environment Variables**, RustRover's **Rust ▸ Environment variables**) apply to every Cargo command OxIDE runs: Cargo sync, builds, runs, tests, rustfmt and the language server (and the Cargo it runs), for example `CARGO_TARGET_DIR=target/ide`. Changing them syncs again and restarts the language server. See [The project's environment variables](doc:run-configurations#the-projects-environment-variables).

## Coding agents and the target folder

Coding agents you start in a Cargo project get `CARGO_TARGET_DIR` set to the project's own `target` folder. An agent working in a worktree of its own therefore reuses your existing build instead of building from scratch. Cargo locks the folder, so if you and an agent build at the same time, the builds take turns. See [Coding agents](doc:coding-agents).

## Rust and Cargo settings

| Settings page | Setting | Default |
|---|---|---|
| Languages & Frameworks ▸ Rust | **Language server**: Rust Glancer or rust-analyzer | Rust Glancer |
| Languages & Frameworks ▸ Rust | **Rust Glancer executable**: empty for one installed, else OxIDE's download | empty |
| Languages & Frameworks ▸ Rust | **rust-analyzer executable** | `rust-analyzer` |
| Languages & Frameworks ▸ Rust | **Type hints**, **Parameter name hints**, **Method chain hints** | on |
| Languages & Frameworks ▸ Rust | **Complete names from other modules, adding their imports** | on |
| Languages & Frameworks ▸ Rust | **Never import** | `core::borrow::Borrow, core::borrow::BorrowMut` |
| Languages & Frameworks ▸ Rust | **Postfix completion (.if, .match, .let, .ok …)** | on |
| Build, Execution, Deployment ▸ Debugger ▸ Rust | **Debugger (lldb-dap)** | `lldb-dap` |
| Build, Execution, Deployment ▸ Debugger ▸ Rust | **Break on panic** | on |
| Build, Execution, Deployment ▸ Debugger ▸ Rust | **Do not step into stdlib (std, core, alloc)** | off |
| Languages & Frameworks ▸ Rust ▸ External Linters | **External tool** (per project) | Clippy |
| Languages & Frameworks ▸ Rust ▸ External Linters | **Additional arguments**, **Channel**, **Environment variables** (per project) | none, Default, none |
| Languages & Frameworks ▸ Rust ▸ External Linters | **Run external linter on the fly** (per project) | on |
| Languages & Frameworks ▸ Rust ▸ Cargo | **Offline mode** (per project): Cargo uses only what's downloaded already; syncs, builds, runs and the language server run with `CARGO_NET_OFFLINE=true`, as `--offline` does. The Cargo window's **Toggle Offline Mode** switches it | off |
| Languages & Frameworks ▸ Rust | **Check for toolchain updates** (see [Toolchain updates](#toolchain-updates)) | on |
| Languages & Frameworks ▸ Rust ▸ Cargo | **Features** (per project) | none: the default features |
| Languages & Frameworks ▸ Rust ▸ Cargo | **Without default features** (per project) | off |
| Languages & Frameworks ▸ Rust ▸ Cargo | **Target** (per project) | this machine's |

### Completion

Completion offers names from modules you haven't imported, and adds the `use` when you pick one; **Never import** lists paths it never offers to import. **Postfix completion** turns an expression followed by a dot and a keyword into the construct around it: type `ready.if` and pick `if` for `if ready { … }`, or use `.match`, `.let`, `.ok`, `.dbg`, `.ref`, `.not` and more. Multi-line results are indented to match the line they're on.

### Features and target

The language server analyzes your code with the crate's default features for this machine. With rust-analyzer, code under `#[cfg(feature = "…")]` for other features, or `#[cfg(target_os = "…")]` for another platform, is shown faded as inactive; Rust Glancer doesn't fade it, but analyzes with the features and target you choose here all the same.

- **Feature checkboxes:** each feature in `Cargo.toml`'s `[features]` table, and each `feature = "…"` in a `cfg` attribute or `cfg!`, has a checkbox in the gutter, ticked while the feature is on (asked for, or on by default, or turned on by one that is). Click it to turn the feature on or off for analysis. The language server restarts with it, and with rust-analyzer the faded code follows. Turning off a default feature turns default features off and keeps the other defaults on.
- **Target:** the status bar shows the target analyzed for (this machine's unless you chose another). Click it to choose from this machine's and those `rustup` has installed.

Both are saved with the project, in **Features**, **Without default features** and **Target** on the Cargo settings page, where you can also type them (feature names separated by commas, or `all`; any target triple).
