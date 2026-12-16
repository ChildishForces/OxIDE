# Roadmap

What's still to come for OxIDE. Finished work isn't kept here: each item is removed in the commit that finishes it, and how it was done is in [`docs/decisions/`](docs/decisions/README.md), [`docs/contributing/`](docs/contributing/README.md) and the git history. This file replaces `PLAN.md` (the original plan, whose proposal is now built), `GAPS.md` (the 2026-11-29 review against RustRover's help) and the finished work plans in `docs/` (D-1100). Git keeps all of them.

## Direction

- **The goal:** a JetBrains-class IDE written entirely in Rust: no webview, no JavaScript, no JVM in OxIDE itself. RustRover and IntelliJ are the reference for how each feature works (D-630).
- **The strategy:**
  - a native platform shaped like IntelliJ's (actions, tool windows, settings, run configurations, inspections, the debugger, VCS);
  - languages through language servers and debug adapters, each language in a crate of its own with its tooling (ADR 0006, ADR 0021);
  - Rust as the flagship (ADR 0004);
  - breadth through more languages and plugins (ADR 0018).
- **Platforms:** macOS first, cross-platform by construction (D-003). Windows and Linux come with their ports, below.
- **The risks still open:**
  - **The UI toolkit on other platforms.** Accessibility, input methods and text rendering are verified on macOS only.
  - **Scope creep toward a total clone.** Each area waits on daily-use value, and the big ones start with an ADR.
  - **What language servers can't express.** IntelliJ-grade refactorings and inspections beyond a server's code actions need OxIDE's own work per language. Java already runs IntelliJ's own analysis out of process (ADR 0019).
- **Prior art to read before reinventing:**
  - Zed (GPUI, extensions), Lapce (Floem), Helix (tree-sitter);
  - rust-analyzer (salsa, VFS);
  - IntelliJ Community's `platform/*-api` modules, as the specification of what to cover.

## How to work an item

1. **Re-check it against the code first.** If it's done already, remove it here and say so in the decision.
2. **Keep the platform and the languages apart** (D-070, ADR 0021): the mechanism in the platform, a language's or tool's specifics in its crate; `tests/profile_boundary.rs` stays green.
3. **Commit at each item or small group.** Log anything non-trivial as a D-entry, update the user docs that change (D-431), and remove the item here in the same commit.
4. **Run the usual checks before each commit** (CLAUDE.md): `cargo fmt --all`, `cargo clippy --workspace --release --all-targets` (zero warnings), `cargo test --workspace`; drawing and layout changes also need the `--verify-partial` runs and `OXIDE_VERIFY_LAYOUT=panic`.

Importance, where given (High, Medium, Low), is the RustRover review's, for a daily Rust IDE.

## Waiting on the maintainers' decisions

Each of these starts with an ADR whose options and recommendation the maintainers choose between.

### S17. Remote development

**Goal:** Working on a project on another machine over SSH, in WSL2, with SSH configurations, and with ports forwarded both ways.

**Notes:** **Starts with an ADR, and the maintainers choose** how OxIDE splits: a thin client with a backend on the remote machine (RustRover's way), or a local UI with remote files, processes and language servers. Its options and a recommendation come first, and the stage's work follows the decision. The split decides what S18's containers build on.

- [ ] **Remote development over SSH (thin client and remote backend)** (High)
- [ ] SSH configurations (Medium)
- [ ] WSL2 projects (Medium)
- [ ] Port forwarding and reverse port forwarding (Medium)

Low gaps placed here by S19 (D-918):

- [ ] Remote development / WSL (Low)
- [ ] SSH configurations and SSH terminal (Low)
- [ ] Rsync and deployment (Low)
- [ ] WSL toolchain (Low)
- [ ] Git from WSL (Low)
- [ ] Predefined sessions in WSL / Dev Container environments (Low)
- [ ] Server access configurations (Low)
- [ ] Remote Host tool window (Low)
- [ ] Upload/download (Low)
- [ ] Upload customization and exclusions (Low)
- [ ] Edit individual remote files (Low)
- [ ] SSH terminal sessions (Low)
- [ ] Run an agent in the cloud (Low)
- [ ] Backend management (Low)
- [ ] Server-to-client flow (connection links) (Low)
- [ ] Dev environment providers (Low)
- [ ] Backend control centre (Low)
- [ ] Files between local and remote (Low)
- [ ] Plugins on the remote host and credential storage on the backend (Low)
- [ ] Fully offline (air-gapped) remote setup (Low)

### S18. Dev Containers and Docker

**Goal:** Starting a Dev Container from `devcontainer.json` (mounting or cloning the sources), from the welcome screen or a Git repository, on local or remote Docker, and Docker integration with registries.

**Notes:** **Starts with an ADR, and the maintainers choose:** how containers are run (the Docker CLI, its API, or the Dev Container CLI) and how much of S17's remote backend they share.

**Needs:** S17's ADR, and whatever of S17 it decides containers rest on.

- [ ] Start a Dev Container from `devcontainer.json`, mounting or cloning the sources (Medium)
- [ ] Dev Container from the Welcome screen or a Git repository, on local or remote Docker (Medium)

Low gaps placed here by S19 (D-918):

- [ ] New ▸ Dev Container Config from templates (Low)
- [ ] `devcontainer.json` editing support (Low)
- [ ] Docker Compose based containers (several services) (Low)
- [ ] Git settings and SSH agent forwarded into the container (Low)
- [ ] Recent Dev Containers and their lifecycle (Low)
- [ ] Podman support (Low)
- [ ] Dev Container CLI (`ijdevc`) (Low)

### Settings sync across machines

- [ ] Settings sync across machines (Backup and Sync) (large): nothing exists; it needs a hosted service, so it starts with a decision for the maintainers on where settings would be kept

### S20. Updates and distribution

**Goal:** update checks, patch updates and What's New, at the very end (maintainer, D-582).

**Notes:** decided in [ADR 0024](docs/adr/0024-updates.md) (D-1129): OxIDE's own updater, in Rust; a signed feed per channel on a static host of ours; Stable and EAP; full downloads first, then patches. Publishing waits on the maintainers' host, domain, CI credentials and signing key. Everything else is built and tested against a local feed (`OXIDE_UPDATE_FEED`).

**Needs:** everything else on this roadmap.

- [ ] Update checks and their UI: Settings ▸ System Settings ▸ Updates, Check for Updates…, the notification, the update dialog (Update and Restart, Download, Ignore This Update, Remind Me Later), offline mode respected (Medium)
- [ ] Installing on macOS: a resumable download, the hash check, staging beside the app, the code-signature check against the team, the swap and relaunch (`--finish-update`), and the DMG as a fallback when the app can't be swapped (Medium)
- [ ] What's New: `docs/releases/<version>.md`, a tab after an update, Help ▸ What's New in OxIDE (Small)
- [ ] Publishing from CI: the archive (`cargo xtask app` makes it) uploaded to the host, and the feeds added to and signed (`cargo xtask feed add`, `feed sign`) and uploaded by `macos-dmg.yml`; release candidates notarized and published to EAP (Small; blocked on the host and the key)
- [ ] Patch updates: CI's per-file binary patches from the last two or three releases, applied to a copy and verified as a full download, falling back to it (Medium)

## Mobile companion

**Goal:** a phone app that lists the agent sessions, shows their transcripts, answers permission cards and questions, and sends prompts, without making OxIDE a way into the user's machine.

**Notes:** decided in [ADR 0026](docs/adr/0026-mobile-companion.md): direct connections first (the local network or the user's VPN; a relay later, if chosen; D-1797172190), TLS 1.3 with pinned P-256 keys (the phone's in the Secure Enclave; D-1797193778), scoped devices with biometrics per approval (D-1797193779), and an iOS app in `apps/ios/` on a shared Rust core (D-1797193780). Its threat model is the checklist for each item. The protocol, `oxide-companion-proto`, is built (D-1797174931), and so is the Mac's side, `oxide-companion`: the listener, pairing, the devices, limits, revocation and the audit log, driven through `Companion`'s calls and events (D-1797215601). The workbench's bridge is built too: Settings ▸ Tools ▸ Mobile Devices, the pairing and devices dialogs, the status bar, and phones' acts through the chat tab's paths, limited to each agent's phone-safe modes (D-1797217479). The iOS app is built: `apps/core` (the shared Rust core over UniFFI) and `apps/ios` (SwiftUI), with `cargo xtask ios-core` and a stand-in Mac, `cargo run -p oxide-companion --example fake-mac` (D-1797218024). It ships through the App Store on the maintainer's developer account (D-1797172324).

- [ ] Stop listening while the Mac sleeps and start again on waking (the platform's sleep notification, through `oxide-ui`), so a phone can't wake a closed laptop's companion (Small)
- [ ] Check each agent's `phone_modes` against its live `availableModes` before release (D-1797217479) (Small)
- [ ] The iOS app on a real iPhone: the Secure Enclave keys and the act key's Face ID prompt, the local network prompt, camera scanning, then TestFlight and App Store submission on the maintainer's account (the app is built and checked in the simulator, D-1797218024) (Small; needs the maintainer's device and account)
- [ ] Prune the pictures and videos phones sent (the data folder's `media/`, D-1797355232), which are kept for the sessions that link them: e.g. with the session's history, or after a time chosen in Settings (Small)
- [ ] Model and mode pickers on the phone: the protocol carries no session's models or modes, so the app can't offer them; a new `PROTOCOL` version with them in `SessionSummary` (or a message of their own), the bridge filling them, and the composer's pickers shown only with the `modes` scope (Small)
- [ ] An external security review before release; then Android, and a relay with notifications if chosen (Medium)

## Platforms and infrastructure

- [ ] **Windows and Linux builds that run** (D-057). Windows passes `cargo check`; Linux needs fontconfig (approved, D-071) for the text stack. Each port brings its own verification of input methods, accessibility and native menus.
- [ ] LCD subpixel antialiasing and text weight matched to each platform on Windows and Linux (D-016, D-069), with their ports.
- [ ] Packaging for Windows (an installer) and Linux (AppImage or Flatpak), beside macOS's signed DMG (D-375). Each ships `LICENSE`, `NOTICE` and `THIRD-PARTY-NOTICES.txt`, as the Mac's app does (D-1102), and fills in muda's About metadata (license and credits) for its About dialog.
- [ ] Continuous integration that runs the checks and holds the performance budgets on reference projects (startup, keystroke latency, indexing), with a corpus of real projects for regression tests.
- [ ] PR Checks' tests compile in under 26 minutes with a cache (D-1164): measure on CI no debug info and `opt-level = 0` for the workspace's crates in the test profile, and leaving the spikes (4 tests, `ra_ap_*`'s dependencies) out of the coverage run; then whether `oxide-workbench` (268k lines, compiled twice and waited on by everything) should be split.
- [ ] Energy measured with `powermetrics` (needs sudo), then the full back-buffer copy removed (D-047).
- [ ] Live verification of Japanese and Pinyin input methods and of VoiceOver speaking (needs a person at the keyboard). The accessibility tree as macOS exposes it already checks out (D-915, D-916).

## Languages and editors

- [ ] **PHP,** with a language server of OxIDE's own in Rust (D-528).
- [ ] **Vue and Astro through TypeScript 7.1's content mappers,** once it ships. Today their servers (Volar) need TypeScript's JavaScript library, so they run on the project's TypeScript 6 or earlier, and Vue's is pinned to 2 in its standalone mode (D-408). Serve those files through the project's TypeScript 7 (`tsc --lsp`, D-371) with the framework's mapper, retire the TypeScript 6 path and the pin, and log a decision that supersedes D-408's Vue and Astro parts.
- [ ] Hierarchy markers in Vue's, Svelte's and Astro's script blocks: run the injected TypeScript/JavaScript finder over the injection layers and map positions back (D-502).
- [ ] Hierarchy markers for Groovy, once it has a language server (D-502).
- [ ] **An Xcode project editor** (D-397), with an ADR when it's designed. Besides the project file as text, a settings screen as Xcode's:
  - the project and its targets in a sidebar;
  - for a target, its General (deployment targets, identity, frameworks), Signing & Capabilities, Build Settings (searchable, with levels resolved as Xcode shows them: target, project, defaults, `.xcconfig`), Build Phases and Info;
  - the schemes.

  Read first, from `xcodebuild -showBuildSettings -json` and the project file; edit the project file later, carefully (OxIDE doesn't write `project.pbxproj` today, D-335).
- [ ] Shader previews: uniform values remembered per file in the project's state folder, and models beyond the plane and the sphere (a cube, a teapot, an OBJ from the project) with a turntable (D-552's S6).
- [ ] Postfix templates of your own, with IntelliJ's editor for them (D-1022).
- [ ] Rust: Structural Search and Replace, through rust-analyzer's `ssr`.
- [ ] Rust: embedded debugging with probe-rs.
- [ ] Variable fonts: variation coordinates applied when rasterizing, then the variable Inter considered (D-136).

## Plugins

**Goal:** a plugin API that covers what IntelliJ's extension points do for a language, an inspection or a tool, inside D-043's sandbox (D-1797045893).

**Notes:** ADR 0025 is accepted with A1 (capabilities declared and consented), B1 (one optional interface per feature) and C1 (host-drawn prompts) (D-1797084764). Items marked *(ADR 0025)* follow it; the rest follow ADR 0018's rule (a contribution goes into `LanguageContributions` first, then the manifest or WIT). Each item is its own PR, documented in `docs/plugins.md`, with an example in `plugins/` where it's code.

- [ ] A design system and a public component API for plugins' UI, starting with an ADR (maintainer, D-061).

### 1. v1's code made first-class, and data mirrored

- [ ] Plugin settings: `[[setting]]` in the manifest as `SettingDef`s, shown under Settings ▸ Plugins ▸ the plugin and passed to its calls; a small key-value store per plugin for state.
- [ ] Data contributions mirrored in the manifest: file types by name and `#!` (`file_types`), New ▸ file kinds and project templates, live templates and postfix templates, typed pairs, dictionary words, documentation pages, a debug adapter (consented like a server), server requests and Optimize Imports' action, Terminal commands.
- [ ] Coding agents from a plugin: an ACP agent's command line as `[[agent]]`, consented like a server (ADR 0014's agents as data).

### 2. Reading the project *(ADR 0025)*

- [ ] Documents and syntax trees as WIT resources, not copied text: tree-sitter queries run by the host (D-043's rule).
- [ ] The project's files read only: list, read, and search through the trigram index.
- [ ] Events: a file opened, changed or saved; the project opened; a commit about to be made (`commit_checks`, IntelliJ's `CheckinHandler`).

### 3. Language features in code *(ADR 0025, B)*

- [ ] Completion (`CompletionContributor`), merged with the server's.
- [ ] Inlay hints, gutter markers and documentation (`InlayHintsProvider`, `LineMarkerProvider`, `DocumentationProvider`).
- [ ] Go to declaration and references (`GotoDeclarationHandler`, `ReferenceContributor`).
- [ ] Typing handlers (Enter, typed characters; `keys`), paste and drop handlers.
- [ ] Formatting: an external formatter's command as data, then a formatter in code.

### 4. Run, debug and test *(ADR 0025, A)*

- [ ] Run configuration templates and runnables (`config_types`, `runnables`; IntelliJ's `ConfigurationType`, `RunConfigurationProducer`).
- [ ] Test output readers for the test tree (IntelliJ's SM test runner's converters).

### 5. Profiles *(ADR 0025, A)*

- [ ] Detecting a project by its marker files as data, with excluded folders, nested files, folder kinds and project-file icons.
- [ ] Profiles in code: project sync, Run Anything, a REPL, Build, libraries, background tasks.

### 6. Prompts *(ADR 0025, C)*

- [ ] Notifications with actions, a text prompt, a choose-from-list popup and progress, drawn by the host.

### 7. Lifecycle

- [ ] Installing, removing and switching plugins without rebuilding the window: the language API's leaked `&'static str`s go first (D-378).
- [ ] **On hold:** OxIDE's own languages as native components installed separately (ADR 0020, D-562 to D-567). The native interface (C ABI or Rust ABI) is undecided; a Rust-dylib spike comes first.

## Small follow-ups

Parts the finished stages left out, each for the reason its decision gives:

- [ ] Edit a selected fragment of another file as a table (IntelliJ's Edit as Table): the table pane shows whole files only (D-1036).
- [ ] WebSocket messages handed to the HTTP Client's response scripts (`onEachMessage`'s `output`): the scripts' sandbox has no way back into a live connection (D-1031).
- [ ] Inline math in the Markdown preview (`$x^2$`): the preview has no inline boxes for pictures (D-1014).
- [ ] JavaScript libraries: downloading `@types` packages and library scopes; Cargo's crates under External Libraries (D-1028).
- [ ] OpenAPI specs: YAML anchors, flow mappings, multi-document files and `$ref`'d parameters (D-1030).
- [ ] The debugger console: objects expanded past one level, attaching to a running Chrome, Reload in Browser (D-1020).
- [ ] Folding and Structure for Sass's indented syntax and Stylus; a Stylus language server (D-1026).
- [ ] A switch to hide TypeScript's suggestion diagnostics (D-1024).
- [ ] XML: namespace-exact schema matching, `xs:key`/`xs:unique`, `xsi:type`, RELAX NG and Schematron (D-1018); Find by XPath across files, XSLT 2.0 and 3.0 (D-1019).
- [ ] PDF export: subset fonts, footnotes at the page's foot (D-1017).
- [ ] Workspace edits to closed files bound to the text they were computed for: the writer checks the file's bytes again before replacing it, so a change another program made after the check isn't overwritten (D-1797096544).
- [ ] Workspace edits that survive a crash mid-apply: a record of the files and folders an edit touched, read at startup to finish or undo it and clear its `.oxide-undo-` links (D-1797100823).
- [ ] Plugin discovery reading a plugin's manifest and component as one snapshot: a replacement landing between the two reads is still possible, though installs now stage in hidden folders (D-1797094242).
- [ ] A long agent session's earlier rows loaded without a hitch: a page added above rebuilds every shown row (they're matched by position) and lays out the whole log, about 30 ms with 600 simple rows; and the per-frame full layout seen in the live app (about 1.7 ms), its caller not yet found (D-1797279653).
- [ ] Plugin removals interrupted after the folder was moved aside: found at startup and put back (not deleted: what was moved wasn't yet checked to be what the user agreed to remove), or kept and shown if the slot was taken meanwhile (D-1797206982).

## Later

Not scheduled: one area to loop back to, and two that are Phase 5.

### L1. AI in the editor

**Left for now (maintainer, D-582); loop back to it** once the stages are under way. It covers inline and full-line completion, next edit suggestions and AI provider setup (AI commit messages came with the agents, D-1077). When it comes back, it starts with an ADR for the maintainer: which models and providers (local, an API, agents over ACP), and what leaves the machine.

- [ ] Full Line code completion (Medium)
- [ ] **Inline code completion (single line and whole block)** (High)
- [ ] Next edit suggestions (Medium)
- [ ] AI provider setup (subscription, own API keys, local models) (Medium)

Low gaps placed here by S19 (D-918):

- [ ] ML-ranked completion (Low)
- [ ] Full Line completion (Low)
- [ ] AI Chat with models (no agent needed) (Low)
- [ ] Code insights (Low)

### P5a. Database tools

**Phase 5** (D-527, confirmed in D-582): connections, introspection, the Database tool window, consoles, results and SQL code assistance. It starts with its ADR. S4's syntax-level SQL injection doesn't wait for this.

- [ ] Data sources (connection configurations) (Medium)
- [ ] Vendor support (Medium)
- [ ] SSH tunnels and SSL (Medium)
- [ ] Transactions (Medium)
- [ ] Schema introspection (Medium)
- [ ] DDL data sources and mappings (Medium)
- [ ] Database tool window (Medium)
- [ ] Query consoles (Medium)
- [ ] Query files and attaching SQL files to a data source (Medium)
- [ ] Executing statements (Medium)
- [ ] User parameters (Medium)
- [ ] Result display (Medium)
- [ ] Schema-aware completion, resolution and inspections (Medium)
- [ ] SQL dialects (Medium)
- [ ] SQL code style and formatter (Medium)
- [ ] Data editor for tables and results (Medium)

Low gaps placed here by S19 (D-918):

- [ ] Database tools (Low)
- [ ] Drivers (Low)
- [ ] Cloud provider connections (Low)
- [ ] Connection options (Low)
- [ ] Sessions (Low)
- [ ] Connectivity troubleshooting and logs (Low)
- [ ] Object management (create and modify UI) (Low)
- [ ] Virtual objects (Low)
- [ ] Editing object source code (Low)
- [ ] Default schema and search path (Low)
- [ ] Query history (Low)
- [ ] Explain plans and flame graphs (Low)
- [ ] Cross-database queries (Low)
- [ ] SQL for MongoDB and DynamoDB queries (Low)
- [ ] PL/SQL debugger (Low)
- [ ] Database Output and Services tool windows (Low)
- [ ] Editing results (Low)
- [ ] Edit INSERT statements as a table (Low)
- [ ] Grid features beyond OxIDE's TableView (Low)
- [ ] Charts and geographic data (Low)
- [ ] Submitting changes (Low)
- [ ] Related-row navigation (Low)
- [ ] MongoDB document editing (Low)
- [ ] Comparing data (Low)
- [ ] Export of data and structure (Low)
- [ ] Data extractors (Low)
- [ ] Import (Low)
- [ ] Full dumps and restores (Low)
- [ ] Database diagrams (Low)
- [ ] Schema diff and migration (Low)
- [ ] Agents working with databases (Low)

### P5b. Plugin marketplace

**Phase 5** (D-527, confirmed in D-582): finding, installing and trusting plugins.

- [ ] Plugin marketplace (browse, search, install, suggested plugins) (Medium)

Low gaps placed here by S19 (D-918):

- [ ] Plugin updates (check, notify, auto-update) and update sources (Low)
- [ ] Custom plugin repositories (Low)
