# OxIDE

A JetBrains-class IDE written entirely in Rust: no webview, no JavaScript, no JVM.

OxIDE is shaped like IntelliJ. It has the same actions, keymap, tool windows, settings, run configurations, inspections, debugger and Git. Its own GPU renderer and widget toolkit draw everything, and it runs at 120 Hz while staying near 0% CPU when idle. Rust is the flagship language, and RustRover is the reference for how things should work. Some forty more languages come built in, each in its own crate, and plugins can add more.

> **Status:** pre-release (version 0.2.1), macOS first. Phase 0 (architecture spikes) and Phase 1 (an IDE usable daily for Rust) are done, as are the stages (S1 to S16, S19 to S26) that closed most of the gaps to RustRover. What's left is in [`ROADMAP.md`](ROADMAP.md): remote development, Dev Containers, settings sync and updates (each waiting on an ADR), the Windows and Linux ports, more languages, then AI completion, database tools and a plugin marketplace.

---

## Contents

- [Requirements](#requirements)
- [Building and running](#building-and-running)
- [The `oxide` command](#the-oxide-command)
- [What's in it](#whats-in-it)
- [Languages](#languages)
- [Coding agents](#coding-agents)
- [Plugins](#plugins)
- [Architecture](#architecture)
- [Repository layout](#repository-layout)
- [Developing OxIDE](#developing-oxide)
- [Documentation](#documentation)
- [Packaging a release](#packaging-a-release)
- [Contributing](#contributing)
- [License](#license)

---

## Requirements

- **macOS 14 or later.** Apple Silicon is the release target. The code is cross-platform by construction (D-003): platform code sits behind `cfg` in `platform` modules, and every dependency also supports Windows and Linux. Those platforms aren't built or tested yet.
- **Rust 1.97 or later** (the workspace's MSRV, needed by wasmtime; D-378). Exception: `spikes/ra-spike` needs 1.98.
- **For plugins:** the `wasm32-wasip2` target (`rustup target add wasm32-wasip2`).
- **Language tools aren't bundled.** OxIDE uses what's installed, as RustRover does:
  - Rust: rustup with rust-analyzer (`rustup component add rust-analyzer`)
  - Swift: Xcode
  - TypeScript and JavaScript: Node, Bun or Deno, plus the project's TypeScript (or TypeScript 7)
  - Java, Kotlin and Groovy: a JDK. Java's language server is prebuilt in `servers/intellij-lsp/dist/`.
  - C#: the .NET SDK
  - Other languages: their usual language server on your `PATH`
  - Git, for version control (or `lore`, for Lore repositories)

## Building and running

```sh
cargo build --release -p oxide-app
./target/release/oxide                 # the welcome screen, or the projects you had open
./target/release/oxide path/to/project # open a folder as the project
```

Release builds are the ones to use: debug builds work, but they're much slower to draw and to analyze.

A sample project to try it on is in `fixtures/axum-service`. Live typing tests belong in a copy of it, because the workbench autosaves (D-076).

To see every reusable widget, use the UI kitchen sink and style guide:

```sh
cargo run --release -p oxide-ui --example kitchen-sink [-- --story Tabs] [--light]
```

## The `oxide` command

```text
oxide [--wait] [DIR | [--line N] [--column M] FILE[:N[:M]]] [FILE…]
oxide -e [--wait] FILE…           LightEdit: files in a window without their project
oxide diff A B                    compare two files
oxide merge LOCAL REMOTE BASE OUT three-way merge (waits until it's done)
oxide format [-r] [-m *.rs,*.toml] PATH…
oxide inspect PROJECT OUTPUT [-d FOLDER]
oxide http …                      run .http request files without a window
oxide docs export FILE [IMAGES]   the user documentation as JSON, for the website
oxide mcp                         the documentation as an MCP server, over stdin/stdout
```

- **Opening files:** opening a file opens its project. The project is what a profile sees (its Cargo workspace, say), or else the nearest folder above the file with `.git`, or else the file's folder (D-127).
- **`--wait`** returns once the files are closed, so OxIDE can be your `$EDITOR`, `git` editor or merge tool.
- **One process:** a second `oxide` hands its request to the one already running, which opens one window per project (ADR 0022).

## What's in it

The [user documentation](crates/oxide-workbench/src/docs/pages/) covers each area in full, and **Help ▸ OxIDE Documentation** shows it in the app. In short:

| Area | What you get |
|---|---|
| **Editor** | Multiple carets, folding, soft wrap, sticky lines, minimap, inlay hints, code vision, bookmarks, splits and editor windows, live templates, spelling and grammar, Local History |
| **Code insight** | Completion with auto-import, Parameter Info, Quick Documentation, semantic highlighting, go to declaration, implementations and usages, Call Hierarchy, File Structure, breadcrumbs |
| **Refactoring** | Rename, Extract and Inline, Change Signature, Move, Refactor This, intentions and quick fixes, Reformat and Optimize Imports |
| **Inspections** | Profiles and severities, suppression, Inspect Code, Code Cleanup, and the Problems tool window |
| **Search** | Search Everywhere (files, classes, symbols, actions, text), Find in Files backed by a trigram index, scopes, the find bar, and the Find tool window |
| **Run and debug** | Run configurations and templates, gutter run markers, the run widget, a test runner, coverage, and a DAP debugger with breakpoints, watches, Evaluate, memory view and disassembly |
| **Git** | Commit tool window, log, branches, diff and merge views, blame, gutter change markers, stash, clone |
| **Tools** | Terminal (tabs, splits, search, command completion), external tools, an HTTP client, diagrams (Mermaid, PlantUML, project structure), file previews (Markdown, CSV as tables, images, fonts, archives), and live UI previews |
| **Workbench** | IntelliJ's tool windows (six anchors, dragged anywhere), settings with a searchable UI and `settings.toml`, Import Settings from VS Code and JetBrains IDEs, keymaps from other editors, themes (dark, light, your own, following the system), Zoom IDE, accessibility (VoiceOver), and voice input with Whisper |

## Languages

Every language is a crate, `crates/oxide-lang-<name>`. A crate supplies the language's grammar and highlighting, symbols, icons, language server, debug adapter and run configuration templates. It also supplies its **tooling profiles**, which are active only when they detect the project (ADR 0006, ADR 0021).

| Language crate | Covers | Tooling profiles |
|---|---|---|
| `rust` (flagship) | Rust | Cargo |
| `swift` | Swift | SwiftPM and Xcode, with live previews |
| `typescript` | JavaScript, JSX, TypeScript, TSX | Node, Bun or Deno |
| `python` | Python | uv, Poetry, pip environments |
| `go` | Go, go.mod, go.sum, go.work | modules and workspaces |
| `java` | Java (IntelliJ's own analysis, through `servers/intellij-lsp`) | Gradle, Maven, the machine's JDKs |
| `kotlin`, `groovy` | Kotlin, Gradle Kotlin scripts; Groovy, Gradle scripts, Jenkinsfiles | Java's |
| `csharp` | C# (Roslyn) | .NET solutions, projects, NuGet |
| `c` | C and C++ | |
| `web`, `html`, `css` | Svelte, Vue, Astro; HTML; CSS, SCSS, LESS | |
| Data and config | JSON, TOML, YAML, XML, CSV/TSV, INI/git config/properties/`.env`/EditorConfig/ignore files, Protocol Buffers, GraphQL, SQL, HCL/Terraform, Nix, Starlark/Bazel | |
| Scripts and build files | Bash, PowerShell, Windows batch, Perl, Ruby, Lua, Dockerfiles, Makefiles, justfiles | |
| Documents | Markdown (with tables, Mermaid, PlantUML), reStructuredText, patches, `.http` request files | |
| Other | WGSL, GLSL and Metal shaders; WIT; regular expressions (injected into other languages' patterns) | |

Platform crates never name a language or a tool. `crates/oxide-workbench/tests/profile_boundary.rs` fails the build if one does, or if a language crate runs processes outside its `run.rs` and `tooling/`.

## Coding agents

Claude Code, Codex, Gemini CLI and opencode run inside OxIDE over the Agent Client Protocol (`oxide-acp`, ADR 0014; each agent in an `oxide-agent-<name>` crate). OxIDE gives them:

- sessions with a chat, file, folder, commit and picture attachments, and skills;
- permissions, questions and plans;
- a review of each change, with notes for the agent and undo;
- worktrees.

OxIDE is also an **MCP server** for agents, inside the app and outside it. Its tools cover problems, symbols, rename, reformat, build, call hierarchy, run configurations, the terminal, files, search, git and the debugger. `oxide mcp` serves the documentation to agents outside the IDE.

## Plugins

Plugins are **WASM components** described in WIT (`wit/`). They run on wasmtime, each in its own store, with no filesystem or network access and an epoch deadline (ADR 0018). A plugin can add:

- a language pack (grammars compiled to WASM, queries, file types);
- components with commands;
- keymaps;
- themes.

A plugin language becomes the same `LanguageContributions` as a built-in one. The examples are `plugins/lang-zig` and `plugins/text-tools`, and [`docs/plugins.md`](docs/plugins.md) explains how to write one.

## Architecture

| Layer | Crate | Notes |
|---|---|---|
| Rendering | `oxide-render` | Its own wgpu renderer: instanced SDF quads, an atlas of glyph sprites and a backdrop blur. Text matched to the platform (Core Text's weight on macOS). [`docs/rendering.md`](docs/rendering.md) |
| UI toolkit | `oxide-ui` | AppKit-style retained widgets (ADR 0001), a SwiftUI-style declarative layer for forms (ADR 0003), keymap → actions → responder chain (ADR 0002), native menus (muda), AccessKit, IME, themes as tokens (ADR 0017), motion tokens, and incremental layout (taffy). Partial redraws and scroll blits are verified pixel-exact against full redraws. [`docs/ui-kit.md`](docs/ui-kit.md), [`docs/ui.md`](docs/ui.md) |
| Text and editor | `oxide-text`, `oxide-editor` | Rope buffer, multiple carets, undo groups, markers that follow edits, folding, wrap, inlays |
| Syntax | `oxide-syntax` | tree-sitter with injections as layers. Parsing never blocks typing: big files parse on a syntax thread (D-077, ADR 0005) |
| Analysis | `oxide-lsp`, `oxide-dap` | Language servers over LSP (rust-analyzer runs out of process, D-065) and debug adapters over DAP. The UI thread only queues requests and gets results as events |
| Core | salsa | A three-tier thread model: the UI thread, an analysis thread that owns the database, and workers on snapshots, with cooperative cancellation. [`docs/core.md`](docs/core.md) |
| Services | `oxide-vcs`, `oxide-git`, `oxide-vcs-lore`, `oxide-terminal`, `oxide-index`, `oxide-net`, `oxide-voice` | What the workbench asks of any version control system (ADR 0027), Git, its first, and Lore; a terminal emulator, Find in Files' trigram index (ADR 0012), the one HTTP client (rustls), and voice input (Whisper) |
| Workbench | `oxide-workbench` | The IDE frame: tool windows, editor tabs, every IDE feature, settings, the documentation. [`docs/workbench.md`](docs/workbench.md) |
| App | `oxide-app` | The `oxide` binary: the languages, profiles, agents and plugins it installs, and the CLI |

### Performance budgets

These are measured, and the numbers are in [`docs/contributing/performance-verification.md`](docs/contributing/performance-verification.md):

- **Frames:** 120 Hz, with a frame's CPU well under 8.33 ms.
- **Idle:** about 0% CPU, or about 0.7% with a blinking caret.
- **Startup:** under a second to a usable window.
- **Typing:** an edit never waits on analysis.

The [Phase 0 report](docs/phase0-report.md) has the spikes' measurements, including a 100k-line file and a 100k-node tree.

### Dependencies

OxIDE is pure Rust except for a few approved exceptions:

- tree-sitter's runtime and grammars;
- `ring`, as rustls's crypto provider;
- fontconfig and native GTK/KDE menus on Linux;
- platform bindings such as objc2.

A new C or C++ dependency needs a decision entry first. Code ported from IntelliJ Community (Apache-2.0) or intellij-rust (MIT) keeps its license and NOTICE text.

## Repository layout

| Path | Contents |
|---|---|
| `crates/` | The product: platform crates, one crate per language, agents, `oxide-keymaps` (other editors' keymaps), `oxide-import` (VS Code and JetBrains settings), `oxide-plugins`, `oxide-app` |
| `spikes/` | Experiments that measure and verify: `render-spike`, `ui-spike`, `kit-spike`, `editor-spike` (the damage verifiers and benchmarks), `core-spike`, `lsp-spike`, `plugin-spike`, and more. Each has a README |
| `servers/intellij-lsp/` | Java's language server: an IntelliJ Community plugin in Kotlin, shipped prebuilt in `dist/` (ADR 0019) |
| `plugins/` | Example plugins |
| `wit/` | The plugin interface (`oxide:plugin`) |
| `fixtures/` | Sample projects to measure against, each its own Cargo workspace |
| `xtask/` | Build and release tasks, the same locally and on CI: `cargo xtask app` (the macOS app, its DMG and the update's archive), `notices` (the app's `THIRD-PARTY-NOTICES.txt`), `set-version`, and the update feeds' `update-key` and `feed` (D-1130). `cargo xtask help` lists them |
| `tools/` | `docs-screenshots/` (the documentation's screenshots), and measurement helpers |
| `packaging/` | The macOS bundle's `Info.plist`, entitlements, icon, About panel credits (`Credits.rtf`) and the DMG's read-me |
| `docs/` | Decisions, ADRs, and the how-it-works docs |

## Developing OxIDE

The working rules are in [`CLAUDE.md`](CLAUDE.md) (`AGENTS.md` points there), and they apply to people and agents alike. The essentials:

- **Pull requests:** every change reaches `main` through a pull request, one per distinct piece of work (a feature, a fix, a small change), on a branch from `main`; release notes are made from them.
- **Decisions:** log each non-trivial decision as a file of its own in [`docs/decisions/`](docs/decisions/README.md), `D-<unix epoch>.md`; the rules they add up to are in [`docs/contributing/`](docs/contributing/README.md). Big, hard-to-reverse choices get an ADR in [`docs/adr/`](docs/adr/).
- **Docs:** keep the how-it-works docs and the user documentation current, and retake screenshots a change shows.

**Before every commit:**

```sh
cargo fmt --all
cargo clippy --workspace --release --all-targets   # zero warnings
cargo test --workspace
```

**Verifying drawing and layout:**

```sh
cargo run --release -p editor-spike -- --verify-partial   # partial redraws vs full ones, pixel-exact
cargo run --release -p ui-spike     -- --verify-partial
cargo run --release -p kit-spike    -- --verify-partial
OXIDE_VERIFY_LAYOUT=panic cargo test --workspace          # incremental layout vs a fresh one
```

**Seeing the app without a screen:** `oxide --snapshot out.png` renders a project window headlessly. You can script it with `OXIDE_SNAPSHOT_INPUT` (actions, typing, clicks, keys) and size it with `OXIDE_SNAPSHOT_SIZE`.

**Finding what's slow:**
- `OXIDE_TRACE_STALLS=1` names slow frames and inputs.
- `OXIDE_TRACE_STEPS=1` gives the cost of each per-frame step.
- `OXIDE_LOG_ACTIONS=1` logs keys and actions.
- `OXIDE_BENCH_ACTIONS` drives actions frame by frame.

All of these are described under "Verification" in `CLAUDE.md`.

## Documentation

| Where | What |
|---|---|
| [`crates/oxide-workbench/src/docs/pages/`](crates/oxide-workbench/src/docs/pages/) | The user documentation, shown in **Help ▸ OxIDE Documentation**. Each language's pages are in its crate's `docs/` |
| [`ROADMAP.md`](ROADMAP.md) | The direction, and everything still to build |
| [`docs/plugin-roadmap.md`](docs/plugin-roadmap.md) | What's still to build of the plugin API, and its guardrails |
| [`docs/contributing/`](docs/contributing/README.md) | The contribution guides: the rules and designs that hold in each area, with why, citing the decisions behind them |
| [`docs/decisions/`](docs/decisions/README.md) | Every decision since December 2026, one file each (`D-<unix epoch>.md`), with why and when to revisit |
| [`docs/adr/`](docs/adr/) | Architecture decision records |
| [`docs/phase0-report.md`](docs/phase0-report.md), [`docs/remote-spike-report.md`](docs/remote-spike-report.md) | Spike reports: the architecture spikes, and running remotely |
| [`docs/plugin-research.md`](docs/plugin-research.md) | The findings behind the plugin decisions |
| `docs/*.md` | How it works: rendering, UI kit, UI host, core, workbench, plugins |

## Packaging a release

```sh
cargo xtask app [--build N] [--no-notarize] [STEP…]
```

This builds `dist/OxIDE.app` and `dist/OxIDE-<version>.dmg` for Apple Silicon (macOS 14+). The app and DMG are signed with the keychain's Developer ID certificate, notarized and stapled (D-375). It also writes `dist/OxIDE-<version>-macos-aarch64.tar.gz`, the notarized app as an update downloads it (ADR 0024), and checks it by unpacking it again. The steps (`build`, `icon`, `assemble`, `sign`, `notarize-app`, `archive`, `dmg`, `notarize-dmg`, `check`) can run one at a time; `--no-notarize` leaves out `notarize-app`, `archive` and `notarize-dmg`. The project's **OxIDE.app (signed)** and **OxIDE.app (release)** pipelines in `.oxide/run.toml` run them in the Build window.

### On CI

`.github/workflows/macos-dmg.yml` builds the same signed, notarized DMG on GitHub Actions (D-1104), on a `macos-26` runner (Apple Silicon, Xcode 26). It runs when a GitHub Release is published, or by hand (Actions ▸ macOS DMG ▸ Run workflow; D-1110).

- **To release:** publish a GitHub Release on a version tag (`v0.3.0`, or `v0.3.0-beta.1`; GitHub can create the tag as you make the release). The tag sets the version the app is built as: the run writes it into `Cargo.toml`'s workspace version, so every crate, About OxIDE, the app's `Info.plist` and the DMG's name have it (D-1115). Once the DMG is attached, the run commits the version (`Cargo.toml` and `Cargo.lock`) to the branch the release was made from, as `Version 0.3.0, set by its release [skip ci]`, so the repository stays in step and the commit starts no workflow (D-1131). It commits on the branch's newest commit, trying again if the branch moves meanwhile, and nothing when the branch has the version already. A release made from a commit rather than a branch has nowhere to commit it: that step fails, after the DMG is attached. A tag that isn't a version fails the run. A draft doesn't start a build; publishing it does.
- **What a run gives:** the DMG and the update's archive as the run's artifact. A release's run also attaches it to that release when it's built, about an hour after publishing. The build number (`CFBundleVersion`) is the run's number.
- **Who can run it (D-1158):** its job runs in the `release` environment, so each run waits until a maintainer approves it (Actions ▸ the run ▸ Review deployments), and only `main` and `v*` tags may use it. Only repository admins can create version tags (a tag ruleset). The release candidate workflow works the same way.
- **What it needs:** secrets of the `release` environment (Settings ▸ Environments ▸ release), not repository secrets, so no other workflow can read them. The run fails without them; they're listed, with how to make each, at the top of the workflow:
  - `MACOS_CERTIFICATE_P12` and `MACOS_CERTIFICATE_PASSWORD`: the Developer ID Application certificate as a base64 `.p12`, and its password;
  - `NOTARY_KEY_P8`, `NOTARY_KEY_ID` and `NOTARY_ISSUER_ID`: an App Store Connect API key, for notarization;
  - `RELEASE_APP_KEY` (a secret) and `RELEASE_APP_CLIENT_ID` (a variable): the private key and Client ID of the release GitHub App, which has Contents read and write on this repository only and is on `main`'s ruleset's bypass list. The version commit is made as its bot, with a token minted just before it (an hour's token; the build takes about that long).

Every pull request to `main` is checked by two more workflows (D-1153), whose results show on the pull request:

- **PR Checks** (`pr-checks.yml`): formatting (`cargo fmt --all --check`, on Linux), then on `macos-26` runners, side by side, Clippy (`cargo clippy --workspace --release --all-targets -- -D warnings`: zero warnings) and the tests, run once under [`cargo llvm-cov`](https://github.com/taiki-e/cargo-llvm-cov) for their coverage (D-1154). It runs again on each push, canceling the run before it, and can run by hand. It also runs on `main` after each merge, the only run that saves the build caches: pull requests restore `main`'s and save none of their own (D-1164).
- **Coverage:** after each test run, a comment on the pull request (one, edited by each run) gives the workspace's line and function coverage, the share of the lines the pull request changed that the tests run, and each changed file's lines not run; the run's summary has it too, and its artifact the lcov file and an HTML report. The job fails if line coverage drops under the floor, `FLOOR` in `xtask/src/coverage.rs` (74%; `main` measured 75.99% when it was set). Spikes, fixtures, plugins and servers aren't counted. Locally: `cargo llvm-cov --workspace --html`, or `cargo llvm-cov report --lcov --output-path lcov.info` then `cargo xtask coverage report --lcov lcov.info --base origin/main`.
- **PR Title** (`pr-title.yml`): the title is a [Conventional Commit](https://www.conventionalcommits.org/)'s header, `type(scope)!: what a user gets` (the scope and `!` optional), the type one of `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`. It runs again when the title is edited. `cargo xtask pr-title "…"` is the same check locally.

`.github/workflows/macos-rc.yml` builds a **release candidate** (D-1118): run it by hand (Actions ▸ macOS Release Candidate ▸ Run workflow) with a version (`0.3.0-rc.1`; a leading `v` is dropped). It writes that version into `Cargo.toml`'s workspace version for the build, as a release's tag does, then builds, signs the app and the DMG, and doesn't notarize them (`cargo xtask app --no-notarize`). The DMG is the run's artifact, named `…-unnotarized`; nothing is published or committed. Gatekeeper won't open it on a double-click: right-click ▸ Open, or `xattr -dr com.apple.quarantine OxIDE.app`. It needs only the certificate's two secrets.

The **iOS companion app** has the same pair (D-1797406901), both uploading to App Store Connect, where the build reaches TestFlight:

- `.github/workflows/ios-rc.yml`, a release candidate: run it by hand (Actions ▸ iOS Release Candidate ▸ Run workflow) with a version. The App Store takes only `X.Y.Z`, so `0.3.0-rc.1` shows there as 0.3.0 and a build number.
- `.github/workflows/ios-release.yml` runs beside the DMG's when a GitHub Release that isn't a pre-release is published, and attaches the `.ipa` to it. Submit the build for review in App Store Connect.

The repository holds no signing settings: the build (`cargo xtask ios-app`) injects them from the provisioning profile. Besides the DMG's App Store Connect API key (a Team key), the `release` environment needs `IOS_CERTIFICATE_P12` and `IOS_CERTIFICATE_PASSWORD` (an Apple Distribution certificate) and `IOS_PROVISIONING_PROFILE` (an App Store profile for the app, base64); `ios-build.yml` says how to make each. To build for your own phone, put `CODE_SIGN_STYLE = Automatic` and your `DEVELOPMENT_TEAM` in `apps/ios/Config/Local.xcconfig`, which git ignores.

## Contributing

Contributions are welcome: bug reports, documentation, languages and code. [`CONTRIBUTING.md`](CONTRIBUTING.md) explains how, [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) is how we treat each other, and [`SECURITY.md`](SECURITY.md) is how to report a vulnerability privately.

## License

Apache License 2.0 (D-1101): see [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE). The licenses of the third-party software OxIDE includes (its crates, grammars, icons and fonts) are in `THIRD-PARTY-NOTICES.txt`, which `cargo xtask notices` writes as the app is packaged (D-1102, D-1106, D-1130); the app carries all three in its Resources, and About OxIDE says so. The crates are still `publish = false`: they aren't on crates.io. Code ported from IntelliJ Community (Apache-2.0) and intellij-rust (MIT) keeps those licenses' notices, and IntelliJ's New UI icons are Apache-2.0 (see `crates/oxide-ui/icons/README.md`). The OxIDE name and logo aren't covered by the license: [`TRADEMARKS.md`](TRADEMARKS.md) says how they may be used.
