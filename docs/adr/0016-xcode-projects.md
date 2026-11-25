# ADR 0016: Xcode projects in a folder-first IDE

- **Status:** accepted (Chris, 2026-11-25), each the recommended option. Logged as D-335.
- **Builds on:** D-127 (a project is a folder; a file opens the project a profile says it belongs to), D-070/ADR 0006 (profiles), ADR 0011 (run configuration templates), D-331 to D-334 (Swift, SwiftPM, previews).

## Context

Every language in OxIDE opens a folder. Swift projects are either folder-shaped (SwiftPM packages, phase 2) or shaped by an Xcode workspace or project: files belong to targets, you run a *scheme* on a *destination*, a workspace can hold several projects and packages, and older projects arrange files in groups that needn't match the folders. sourcekit-lsp understands an Xcode project only through a build server that gives each file's compiler arguments.

What's on this Mac: Chris's two apps (Noise Machine, Watcher) are Xcode 16+ projects (`objectVersion = 77`) built on **synchronized folders** (`PBXFileSystemSynchronizedRootGroup`, five each, two or three plain groups): their folders are what Xcode's navigator shows. A `.xcodeproj` is a folder on disk, so `profile::project_root` would make the bundle itself the root if one were opened from the Finder.

## Decision

1. **The folder is the project; an Xcode container is its active build context.** Opening a folder finds its `.xcworkspace`s and `.xcodeproj`s (a workspace before the projects it contains; the one at the top, else the nearest). One is active, chosen in the title bar when there are several and remembered per project. Opening a `.xcodeproj` or `.xcworkspace` (Finder, command line, recent projects) opens its folder with that one active. A `Package.swift` beside it keeps the Swift Package window (local packages are a workspace's members too). Rejected: workspace-first, as Xcode and AppCode do: unlike every other language here, and files outside the workspace (scripts, docs, CI) would vanish from view.
2. **The Project tool window shows files, plus an Xcode view.** Files on disk by default, exact for synchronized folders. A view switch (IntelliJ's Project / Project Files) adds **Xcode**: the active container's projects, their targets, and each target's synchronized folders and groups as Xcode lists them, with target membership; for older group-based projects and for seeing what builds where. Writes (new file, move, rename) stay file-system operations: right for synchronized folders. In a group-based project a new file isn't added to a target, and OxIDE says so rather than editing `project.pbxproj` (a later step if wanted).
3. **Schemes are run configurations; a destination picker sits beside them.** Each scheme of the active container is a detected configuration (the Xcode template, ADR 0011: build, run, test, debug through `xcodebuild` and, for simulators, `simctl`). A destination picker (My Mac, then simulators by OS, devices later) shows beside the run configuration picker only for configurations that have destinations: a platform hook, naming no tool. As AppCode did it, and the run widget every language uses.
4. **OxIDE answers sourcekit-lsp as the build server.** The Swift profile speaks BSP (the build server protocol sourcekit-lsp reads from `buildServer.json`) in Rust: each file's target and compiler arguments, from `xcodebuild -showBuildSettings` and the arguments of its last build, refreshed when the project file or the build changes. Nothing else to install. Rejected: relying on the third-party `xcode-build-server` (Python, installed separately).

## Consequences

- Xcode projects behave like any OxIDE project (open, search, Git, agents), with Xcode's build model added rather than replacing the folder.
- The active container is a new piece of project state; profiles get a way to put a picker in the title bar (the destination) and a second Project view.
- The build server is the largest part: it decides how good completion and diagnostics are in an Xcode project, and it needs a build's arguments, so a project never built gets them after its first build (or OxIDE starts one).
- Previews in Xcode projects (phase 5's end) use the same thunk, linked against the scheme's build products for My Mac.
