# Contribution guides

What someone changing OxIDE needs to know, area by area: the rules and designs that hold today, and why. They were collated in December 2026 from the old decision log (`D-001` to `D-1164`), and they grow with each new decision in [`../decisions/`](../decisions/README.md).

Start with [`../../CLAUDE.md`](../../CLAUDE.md) (the working rules in short) and [`../../CONTRIBUTING.md`](../../CONTRIBUTING.md), then read the guide for the area you're changing. The how-it-works docs beside this folder (`../rendering.md`, `../ui-kit.md`, `../ui.md`, `../core.md`, `../workbench.md`, `../plugins.md`) explain the mechanics; these guides say what to do and why.

## The guides

| Guide | Covers |
|---|---|
| [Architecture and repository layout](architecture.md) | Start here: the layers and their crates, the performance budgets, what each folder holds, where the documentation is |
| [Process](process.md) | Decisions and ADRs, the roadmap, pull requests, honest reporting, safe live testing, documentation and its conventions |
| [Licensing and dependencies](licensing-dependencies.md) | The license, which dependencies are allowed, MSRV and the workspace, the HTTP client, ported code, third-party notices |
| [Build and release](build-release.md) | Build profiles, `cargo xtask`, the macOS app, versions, releases and release candidates, PR checks, updates |
| [Rendering](rendering.md) | `oxide-render`: the GPU, the scene and its primitives, color and blending, text, fonts, atlases, images |
| [The UI framework](ui-framework.md) | `oxide-ui::kit`: layout, damage, scrolling, motion, themes, focus, overlays, the widgets, declarative views, accessibility, the kitchen sink |
| [Input, windows and the platform layer](input-and-platform.md) | The host and event loop, energy, windows, zoom, keys and actions, menus, text input, native services |
| [The editor](editor.md) | `oxide-text` and `oxide-editor`: drawing, the gutter, folding and inlays, editing, completion, find, saving, diff and merge, viewers |
| [The workbench](workbench.md) | The IDE frame: tool windows, the editor area, the Project view, search, navigation, settings, menus, project windows, documentation |
| [Analysis and language servers](core-language-servers.md) | Salsa and threading, `oxide-lsp`, applying server results, diagnostics, completion, code actions, intentions, inspections |
| [Languages](languages.md) | The language and tooling model, syntax highlighting and injections, and every language without a guide of its own |
| ↳ [Rust](languages-rust.md), [JavaScript and TypeScript](languages-typescript.md), [Java, Kotlin and Groovy](languages-jvm.md), [Swift and Xcode](languages-swift.md), [Python](languages-python.md), [C# and .NET](languages-csharp.md), [Markdown and diagrams](languages-markdown.md), [HTTP Client](languages-http.md) | Each language's grammar, servers, editing, running and tooling |
| [Version control](vcs.md) | `oxide-git` and the Git UI: committing, branches, the log, history, conflicts, worktrees, GitHub and GitLab |
| [Running, debugging and testing](run-debug-test.md) | Run configurations, the Run and Build windows, the test runner, coverage, the debugger, the terminal, previews, Services and Dev Containers |
| [Coding agents, MCP and voice](agents-ai.md) | ACP agents, sessions and the chat, permissions, agents' edits, the IDE's tools and MCP server, voice input |
| [Plugins](plugins.md) | The plugin model: WASM components, grammars, language packs, components |
| [Performance and verification](performance-verification.md) | Budgets, measuring, the damage verifiers, snapshots, tests, and the measured results (the spikes' included) |

## Old decision numbers

Every old `D-NNN` cited in the code and docs appears in these guides, next to the rule it led to or, at the end of each guide, under **Superseded and historical decisions**. Search this folder for the number to find it. An old entry's full text is in git history (`git show e6c7cf98:docs/decisions.md`).

## Keeping them current

A pull request that adds or changes a rule records the decision in [`../decisions/`](../decisions/README.md) and updates the guide here in the same pull request, citing the new decision's id. State the rule as it now holds (don't append a changelog), and move what it replaces to the guide's **Superseded and historical decisions**.
