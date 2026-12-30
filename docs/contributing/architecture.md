# Architecture and repository layout

A map of OxIDE for someone new to its code: the layers and the crate each lives in, the performance budgets they're held to, what's in each folder, and where each kind of documentation is. The rules for changing a layer are in its own guide ([the list](README.md)).

## The layers

| Layer | Crate | Notes |
|---|---|---|
| Rendering | `oxide-render` | Its own wgpu renderer: instanced SDF quads, an atlas of glyph sprites and a backdrop blur. Text matched to the platform (Core Text's weight on macOS). [`docs/rendering.md`](../rendering.md) |
| UI toolkit | `oxide-ui` | AppKit-style retained widgets (ADR 0001), a SwiftUI-style declarative layer for forms (ADR 0003), keymap → actions → responder chain (ADR 0002), native menus (muda), AccessKit, IME, themes as tokens (ADR 0017), motion tokens, and incremental layout (taffy). Partial redraws and scroll blits are verified pixel-exact against full redraws. [`docs/ui-kit.md`](../ui-kit.md), [`docs/ui.md`](../ui.md) |
| Text and editor | `oxide-text`, `oxide-editor` | Rope buffer, multiple carets, undo groups, markers that follow edits, folding, wrap, inlays |
| Syntax | `oxide-syntax` | tree-sitter with injections as layers. Parsing never blocks typing: big files parse on a syntax thread (D-077, ADR 0005) |
| Analysis | `oxide-lsp`, `oxide-dap` | Language servers over LSP (rust-analyzer runs out of process, D-065) and debug adapters over DAP. The UI thread only queues requests and gets results as events |
| Core | salsa | A three-tier thread model: the UI thread, an analysis thread that owns the database, and workers on snapshots, with cooperative cancellation. [`docs/core.md`](../core.md) |
| Services | `oxide-vcs`, `oxide-git`, `oxide-vcs-lore`, `oxide-vcs-jj`, `oxide-terminal`, `oxide-index`, `oxide-net`, `oxide-voice` | What the workbench asks of any version control system (ADR 0027), Git, its first, Lore and jj; a terminal emulator, Find in Files' trigram index (ADR 0012), the one HTTP client (rustls), and voice input (Whisper) |
| Workbench | `oxide-workbench` | The IDE frame: tool windows, editor tabs, every IDE feature, settings, the documentation. [`docs/workbench.md`](../workbench.md) |
| App | `oxide-app` | The `oxide` binary: the languages, profiles, agents and plugins it installs, and the CLI |

Every language is a crate, `crates/oxide-lang-<name>`: its grammar and highlighting, symbols, icons, language server, debug adapter and run configuration templates, and its **tooling profiles**, which are active only when they detect the project (ADR 0006, ADR 0021; see [Languages](languages.md)). Coding agents are crates too, `crates/oxide-agent-<name>` (ADR 0014). Platform crates never name a language or a tool: `crates/oxide-workbench/tests/profile_boundary.rs` fails the build if one does, or if a language crate runs processes outside its `run.rs` and `tooling/`.

One `oxide` process runs at a time: a second one hands its request to the first, which opens one window per project (ADR 0022).

## Performance budgets

These are measured, and the numbers are in [`docs/contributing/performance-verification.md`](performance-verification.md):

- **Frames:** 120 Hz, with a frame's CPU well under 8.33 ms.
- **Idle:** about 0% CPU, or about 0.7% with a blinking caret.
- **Startup:** under a second to a usable window.
- **Typing:** an edit never waits on analysis.

The [Phase 0 report](../phase0-report.md) has the spikes' measurements, including a 100k-line file and a 100k-node tree.

## Dependencies

OxIDE is pure Rust except for a few approved exceptions:

- tree-sitter's runtime and grammars;
- `ring`, as rustls's crypto provider;
- fontconfig and native GTK/KDE menus on Linux;
- platform bindings such as objc2.

A new C or C++ dependency needs a decision entry first. Code ported from IntelliJ Community (Apache-2.0) or intellij-rust (MIT) keeps its license and NOTICE text. The rules in full are in [Licensing and dependencies](licensing-dependencies.md).

## Repository layout

| Path | Contents |
|---|---|
| `crates/` | The product: platform crates, one crate per language, agents, `oxide-keymaps` (other editors' keymaps), `oxide-import` (VS Code and JetBrains settings), `oxide-plugins`, `oxide-app` |
| `spikes/` | Experiments that measure and verify: `render-spike`, `ui-spike`, `kit-spike`, `editor-spike` (the damage verifiers and benchmarks), `core-spike`, `lsp-spike`, and more. Each has a README |
| `servers/intellij-lsp/` | Java's language server: an IntelliJ Community plugin in Kotlin, shipped prebuilt in `dist/` (ADR 0019) |
| `plugins/` | Example plugins |
| `wit/` | The plugin interface (`oxide:plugin`) |
| `fixtures/` | Sample projects to measure against, each its own Cargo workspace |
| `xtask/` | Build and release tasks, the same locally and on CI: `cargo xtask app` (the macOS app, its DMG and the update's archive), `notices` (the app's `THIRD-PARTY-NOTICES.txt`), `set-version`, and the update feeds' `update-key` and `feed` (D-1130). `cargo xtask help` lists them |
| `tools/` | `docs-screenshots/` (the documentation's screenshots), and measurement helpers |
| `packaging/` | The macOS bundle's `Info.plist`, entitlements, icon, About panel credits (`Credits.rtf`) and the DMG's read-me |
| `docs/` | Decisions, ADRs, these guides, the how-it-works docs, and the README's icon (`images/`) |

## Where the documentation is

| Where | What |
|---|---|
| [`crates/oxide-workbench/src/docs/pages/`](../../crates/oxide-workbench/src/docs/pages/) | The user documentation, shown in **Help ▸ OxIDE Documentation**. Each language's pages are in its crate's `docs/` |
| [`ROADMAP.md`](../../ROADMAP.md) | The direction, and everything still to build |
| [`docs/plugin-roadmap.md`](../plugin-roadmap.md) | What's still to build of the plugin API, and its guardrails |
| [`docs/contributing/`](README.md) | The contribution guides: the rules and designs that hold in each area, with why, citing the decisions behind them |
| [`docs/decisions/`](../decisions/README.md) | Every decision since December 2026, one file each (`D-<unix epoch>.md`), with why and when to revisit |
| [`docs/adr/`](../adr/) | Architecture decision records |
| [`docs/phase0-report.md`](../phase0-report.md), [`docs/remote-spike-report.md`](../remote-spike-report.md) | Spike reports: the architecture spikes, and running remotely |
| [`docs/plugin-research.md`](../plugin-research.md) | The findings behind the plugin decisions |
| `docs/*.md` | How it works: rendering, UI kit, UI host, core, workbench, plugins |
