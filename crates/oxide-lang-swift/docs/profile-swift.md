---
id: profile-swift
title: Swift, SwiftPM and Xcode
group: Languages
order: 93
summary: Working with Swift in OxIDE, covering SwiftPM packages and Xcode projects, sourcekit-lsp, toolchains, running and testing, debugging with lldb-dap, and live SwiftUI previews.
icon: main.swift
---
OxIDE supports Swift in two parts. The **Swift language** is always on. It gives you highlighting, folding, sticky headers, Structure and breadcrumbs, doc comments rendered in place, sourcekit-lsp for code insight, lldb-dap for debugging, the gutter's ▶ and the Swift Package and Xcode run configuration types. The **Swift profile** turns on when the project is a Swift package or holds an Xcode project. It adds the Swift Package tool window, package sync, the Xcode view, code insight for Xcode projects and SwiftUI live previews. To learn how languages and profiles fit together, see [Languages and profiles](doc:languages-and-profiles).

## When the Swift profile turns on

The profile turns on when the project folder has:

- a `Package.swift` file, or
- an Xcode workspace (`.xcworkspace`) or project (`.xcodeproj`), up to three folders down. Bundles, hidden folders and build output such as `.build`, `DerivedData` and `build` aren't searched.

When you open a Swift file on its own, OxIDE opens the package it belongs to. If packages are nested, that's the outermost `Package.swift` above the file. Without a package, OxIDE opens the outermost folder above the file that holds an Xcode workspace or project.

If you open an `.xcodeproj` or `.xcworkspace` itself, from the Finder or the command line, OxIDE opens the folder it's in and makes that container the active one (see [Xcode workspaces and projects](#xcode-workspaces-and-projects)).

You can switch profiles in the title bar's profile picker. Choose **Automatic** to use every profile that fits the project, or pick one profile.

## Creating a Swift package

To create a Swift package, choose {{action:ide.newProject}} and pick one of the **Swift** templates:

| Template | What it creates |
|---|---|
| Executable package | `Package.swift` with an executable target, `Sources/<Name>/main.swift` printing "Hello, world!", and a `.gitignore` |
| Library package | `Package.swift` with a library product and target and a test target, a source file, a Swift Testing test in `Tests/<Name>Tests/`, and a `.gitignore` |

The target name comes from the folder name, written as an identifier with each word capitalized: `my app` becomes `MyApp`. The packages use tools version 6.0. OxIDE writes the files itself and doesn't run `swift package init`.

## The Swift Package tool window

The **Swift Package** tool window is on the right. Open it with {{action:toolwindow.swiftpm}}. It shows the package from its last sync:

- **Products**, with each product's kind on the right (executable, library, plugin, macro and so on).
- **Targets**, each with an icon for its kind: executable, library, macro, plugin or test.
- **Dependencies**, each showing the version pinned in `Package.resolved`. If nothing is pinned, you see the requirement instead, such as `1.3.0..<2.0.0`, `branch main` or `local`.

The tree opens fully the first time it appears. If the folder also holds Xcode containers, they come first, in an **Xcode** section, with the active one marked **active**.

- **Filter:** type in the field at the top to keep only the rows whose name contains the text. Case doesn't matter. Matches are highlighted and every folder opens while you filter.
- **Open a file:** double-click a row or press Enter. A target opens its first source file and the package opens its `Package.swift`. A local dependency opens its own `Package.swift`.
- **Toolbar:** **Sync Swift Package** (the refresh icon), **Expand All** and **Collapse All**.

## Syncing the package

A sync runs `swift --version` and then `swift package describe --type json`, and refreshes the Swift Package tool window. Sync runs:

- when the project opens;
- when `Package.swift` or `Package.resolved` changes, unless you turn this off in Settings ▸ Languages & Frameworks ▸ Swift ▸ Swift Package Manager ▸ **Sync when Package.swift changes**;
- when you ask for it.

Each sync's steps and output appear in the **Sync** tab of the Build tool window. That tab has buttons to run the sync again or stop it. While a sync runs, the status bar shows "Syncing Swift package". If a sync fails, the Swift Package tool window shows why.

| Command | What it does |
|---|---|
| {{action:swift.sync}} | Reads the package again |
| {{action:swift.resolve}} | Runs `swift package resolve`, then syncs |
| {{action:swift.update}} | Runs `swift package update`, then syncs |

You can find these commands with {{action:ide.findAction}}. OxIDE runs `swift` from the toolchain you chose (see [Choosing a Swift toolchain](#choosing-a-swift-toolchain)).

## Excluded folders and file icons

When the profile is on:

- `.build` and `.swiftpm` are excluded, so they stay out of search and indexing.
- `.xcodeproj` and `.xcworkspace` bundles each show as a single item in the Project tool window, with their own icons, and their contents aren't listed.
- `Package.swift` and `Package.resolved` get their own icons. Swift files (`.swift`, `.swiftinterface`) get the Swift icon in every project.
- Next to a `Package.swift`, the `Sources` folder is marked as sources and `Tests` as test sources.

## Context actions

{{action:editor.showIntentionActions}} lists sourcekit-lsp's refactorings with OxIDE's own: **Invert 'if' condition**, **Merge nested 'if's**, **Replace 'if else' with '?:'** and back, **Invert conditional expression**, **Flip** a comparison's operands and **Apply De Morgan's law**. They apply to an `if` with one plain condition (not `if let` or several conditions). {{action:editor.surroundWith}} offers if, if/else, while, repeat/while, for and do/catch; {{action:editor.unwrap}} removes the statement around the caret, keeping its body.

## Xcode workspaces and projects

An Xcode workspace or project in the folder is a **container**: a context to build, run and get code insight from. Only one container is active at a time. If the folder holds several, OxIDE picks one automatically. It prefers a workspace to a project and a container nearer the top of the folder to a deeper one, and breaks ties by name.

To choose the active container, open Settings ▸ Languages & Frameworks ▸ Swift ▸ Xcode and use **Xcode project**. **Automatic** shows which container it picks, for example "Automatic (Notes.xcworkspace)". Each container is also listed by its path in the folder. OxIDE saves this setting for each project. The Swift Package tool window marks the active container.

## The Xcode view in the Project tool window

In a folder with an Xcode container, the Project tool window's header has a switch between **Files** and **Xcode**. The Xcode view shows the active container's projects the way Xcode's navigator does. A workspace shows each of its projects.

- **Navigator:** groups, files and synchronized folders. A synchronized folder lists what's on disk in it.
- **Target membership:** the targets that build a file or folder appear on the right. A file in a synchronized folder shows its targets only when they differ from the folder's. A file that no target builds shows "no target".
- **Targets:** each target with its kind.
- **Package Dependencies:** local packages and packages fetched from a URL.

Double-click a row or press Enter to open a file. A local package opens its `Package.swift`. The view updates when you change the active container or when files in the folder change.

## Code insight in Xcode projects

sourcekit-lsp needs a build server to give completion, navigation and errors across the files of an Xcode project. OxIDE can be that build server. The first time you open an Xcode project that has no `buildServer.json`, OxIDE asks:

> **Set up code insight for this Xcode project?** Completion, navigation and errors across files need a build server. OxIDE can be it: it adds buildServer.json to the project's folder, naming OxIDE. Add it to .gitignore, or commit it if everyone uses OxIDE.

- **Set Up** writes `buildServer.json` beside the active container and restarts the language servers.
- **Not Now** is remembered for that project, and OxIDE doesn't ask again. The answer is saved outside the project.

To set it up later, or again, run {{action:swift.setupBuildServer}}. OxIDE keeps its own `buildServer.json` up to date, for example when you choose another container, and restarts the language server when the file changes.

The build server reads each file's compiler settings from `xcodebuild` for each scheme, test targets included. It doesn't build anything for this and caches the result until the project files change. Before indexing a target, it builds the target's scheme for My Mac so that the modules the target imports exist.

## Language server: sourcekit-lsp

OxIDE runs **sourcekit-lsp** from your chosen toolchain. For each file, it starts the server in:

1. the outermost folder above the file with a `Package.swift`; otherwise
2. the nearest folder above it with a `buildServer.json`, a `compile_commands.json`, a `.sourcekit-lsp` folder or an Xcode workspace or project; otherwise
3. the repository root.

To restart the server, use {{action:ide.restartLanguageServers}}.

## Choosing a Swift toolchain

sourcekit-lsp, lldb-dap and builds all come from one toolchain. Choose it in Settings ▸ Languages & Frameworks ▸ Swift ▸ **Toolchain**. You can set it for all projects or for one project. The list shows:

- **Automatic**, the default (see below);
- each Xcode in `/Applications`, with the one `xcode-select` chose marked **(xcode-select)**;
- toolchains installed by swift.org's installers or swiftly in `~/Library/Developer/Toolchains` and `/Library/Developer/Toolchains`, with swiftly's current one marked **(swiftly)**. On Linux, swiftly's toolchains are listed too.

With **Automatic**, OxIDE chooses for each project:

1. If the project or a folder above it has a `.swift-version` file and swiftly is installed, swiftly's proxy is used, so the version in that file applies.
2. Otherwise, the tool on your `PATH` is used. On a Mac that's normally the Xcode that `xcode-select` chose.
3. Otherwise, swiftly's tool is used, and failing that the selected Xcode's.

SwiftUI previews are an exception. With Automatic, they build with the selected Xcode's compiler, because only the compiler that came with Xcode's SDKs can build against them.

## Running from the gutter

A ▶ appears in the gutter next to:

- a type marked `@main`, and the first line of code in a target's `main.swift`;
- an `XCTestCase` subclass (all its tests) and each of its `test…()` methods;
- a swift-testing `@Suite` type, or any type with `@Test` functions (all its tests), and each `@Test` function.

In a package, a main runs `swift run <target>`, and a test or group runs `swift test --filter` for just that test or group. In an Xcode project, `@main` runs the scheme named after its folder, and a test runs the container's scheme with only that test. For more on running and results, see [Run configurations](doc:run-configurations) and [Tests](doc:tests).

## The Swift Package run configuration

A **Swift Package** run configuration runs a `swift` command in the package's folder. It uses the `swift` from your chosen toolchain.

| Field | What it's for |
|---|---|
| Arguments | Everything after `swift`: `run`, `build` or `test` and their options, for example `run greet` |
| Working directory | Where it runs; the project root if left empty |

OxIDE suggests `swift run <product>` for each executable product and `swift test` if the package has tests. When the arguments start with `test`, results go to the test runner. OxIDE reads both XCTest's output and swift-testing's results, and each test is named `Target::Type::test`. Run configuration types and their fields are listed in [Run configuration types](doc:reference-run-types).

## Xcode run configurations

An **Xcode** run configuration builds a scheme with `xcodebuild` and runs, tests or just builds it.

| Field | What it's for |
|---|---|
| Scheme | The scheme to build, for example `Notes` |
| Action | **Run**, **Test** or **Build** |
| Configuration | **Debug** or **Release** |
| Destination | `macos` for My Mac, or a simulator; also chosen in the title bar |
| Only tests | For Test: limit it to a target, class or method, for example `NotesTests/NotesTests/testBullet` |
| Workspace or project | The container to use; the active one if left empty |

OxIDE suggests a configuration for each scheme of the active container, set to run on My Mac. Builds go to a DerivedData folder in OxIDE's cache, so nothing is written into your project.

- **Run on My Mac** builds and then starts the app. Its output appears in the Run console.
- **Run on a simulator** boots the device, opens Simulator, installs the app and launches it there, with its console output in OxIDE.
- **Test** runs `xcodebuild test` and reports results to the test runner.

### Choosing a destination

For an Xcode configuration, the run widget in the title bar has a second chooser after the configuration's name, such as **Notes ▾ My Mac ▾**. It lists **My Mac** and then the available iOS simulators, newest iOS first, for example "iPhone 18 Pro (iOS 27.2)". Choosing one changes the configuration's destination and saves it.

## Debugging with lldb-dap

Swift programs are debugged with **lldb-dap**, from your chosen toolchain. For more on breakpoints, stepping and variables, see [Debugger](doc:debugger).

- **Swift Package, `run <product>`:** OxIDE builds the product with `swift build --product` and launches it under the debugger. Arguments after `--` are passed to the program. Name the product in the arguments, as in `run greet`.
- **Swift Package, `test`:** OxIDE builds the tests and runs the test bundle under the debugger through XCTest. If you used `--filter`, only that test runs. This needs Xcode's `xctest`.
- **Xcode:** debugging works with the **Run** action on **My Mac**. OxIDE builds the scheme and launches the app's executable under the debugger. You can't debug on a simulator yet.

## SwiftUI live previews

OxIDE shows a file's SwiftUI `#Preview`s live in the **Preview** tool window, which opens on the right. Open it with {{action:toolwindow.preview}}. For the window itself, see [Live preview](doc:live-preview).

### Showing a preview

1. Open a Swift file that has a `#Preview` block. It can be in a package's target or in an Xcode project's target.
2. Click the ▶ in the gutter next to the `#Preview`.

The preview builds and appears in the Preview tool window. It stays there when you switch to another file. Choose a file's other previews from the picker in the window's toolbar. A named preview (`#Preview("Card")`) shows its name.

![A notes app's live preview beside its code, in a Mac window: the window resized by its corner, a note typed and added, then the device switched to an iPhone simulator](screenshot:swiftui-preview)

### The preview toolbar

| Control | What it does |
|---|---|
| Preview picker | Chooses which of the file's previews to show |
| Device | **My Mac**, or an iOS simulator |
| Dark / Light | The preview's appearance |
| Refresh | Builds everything again from scratch |

### Working with a preview

- **Live updates:** the preview rebuilds when you save the file or pause typing. If only the previewed file changed, OxIDE compiles just that file and loads it into the preview already showing, which usually takes about half a second. If other sources or the package manifest changed, the target is built again first.
- **Interaction:** the preview is live. You can click, scroll and type into it.
- **Window frame:** on My Mac, the preview is drawn in a window frame with its title, as in Xcode's canvas.
- **Resizing:** drag the curved handle just outside the preview's bottom-right corner to resize its window, and the view lays itself out in the new size. Double-click the handle to return to the view's own size. The size you set is kept when the preview rebuilds.
- **Traits:** `.fixedLayout(width:height:)` sets the preview's frame, and `@Previewable` declarations in a preview's body work as they do in Xcode.

### Previews on an iOS simulator

Choose a simulator from the **Device** chooser to build the preview for iOS and show it on that device. The simulator boots without opening the Simulator app, and the preview shows the device's own screen. Clicks and drags reach it as touches, and keys as keyboard input. The device stays booted after the preview closes. This needs Xcode's iOS platform, which provides the iOS Simulator SDK. In an Xcode project, the scheme that builds the file must support the iOS Simulator. If it doesn't, the preview says so.

### Previews in Xcode projects

A file in an Xcode project's target previews too. OxIDE builds the scheme that builds the file's target and then compiles the preview against it. This uses the same compiler settings as [code insight](#code-insight-in-xcode-projects).

### When a preview can't show

Problems appear in the Preview tool window's status line. Common ones:

| Message | What to do |
|---|---|
| Line 38: … | A compile error in the file, with its line number |
| No previews in this file | Add a `#Preview` block |
| Previews are for files in a package or an Xcode project | Move the file into a package target or an Xcode project |
| No scheme builds this file (its target isn't in a scheme) | Add the target to a scheme in Xcode |
| "Scheme" doesn't build for the iOS Simulator | Choose My Mac, or a scheme that supports iOS |
| No iOS Simulator SDK: install Xcode's iOS platform | Install the iOS platform in Xcode |
| The preview stopped: … | The preview crashed; the last line from the runtime explains why. Choose a preview to start it again |

Previews run only on macOS. A package's previews build with at least a macOS 14 deployment target.

## Settings for Swift

| Setting | Where | What it does |
|---|---|---|
| Toolchain | Settings ▸ Languages & Frameworks ▸ Swift | The toolchain for sourcekit-lsp, lldb-dap and builds. Can be set per project |
| Xcode project | Settings ▸ Languages & Frameworks ▸ Swift ▸ Xcode | The active Xcode workspace or project. Saved per project |
| Sync when Package.swift changes | Settings ▸ Languages & Frameworks ▸ Swift ▸ Swift Package Manager | Syncs the package automatically when `Package.swift` or `Package.resolved` changes |

For more about settings, see [Settings](doc:settings) and [all settings](doc:reference-settings).
