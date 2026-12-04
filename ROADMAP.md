# Roadmap

What's left of the work to close the gaps between OxIDE and RustRover. [`GAPS.md`](GAPS.md) (2026-11-29) lists the gaps; `docs/ROADMAP-GAPS.md` staged them (D-581, D-582). Stages S1 to S16 and S19 to S26 are done; how each gap was closed is in [`docs/decisions.md`](docs/decisions.md) (D-583 to D-1036) and the git history. This file keeps only what's still open (D-1037).

## How to work an item

1. **Re-check it against the code first.** GAPS.md's states are reviewers' judgement. If it's done already, remove it here and say so in the decision.
2. **Keep the platform and the languages apart** (D-070, ADR 0021): the mechanism in the platform, a language's or tool's specifics in its crate; `tests/profile_boundary.rs` stays green.
3. **Commit at each item or small group.** Log anything non-trivial as a D-entry, update the user docs that change (D-431), and remove the item here in the same commit.
4. **Run the usual checks before each commit** (CLAUDE.md): `cargo fmt --all`, `cargo clippy --workspace --release --all-targets` (zero warnings), `cargo test --workspace`; drawing and layout changes also need the `--verify-partial` runs and `OXIDE_VERIFY_LAYOUT=panic`.

## Waiting on Chris's decisions

Each of these starts with an ADR whose options and recommendation Chris chooses between.

### S17. Remote development

**Goal:** Working on a project on another machine over SSH, in WSL2, with SSH configurations, and with ports forwarded both ways.

**Notes:** **Starts with an ADR, and Chris chooses** how OxIDE splits: a thin client with a backend on the remote machine (RustRover's way), or a local UI with remote files, processes and language servers. Its options and a recommendation come first, and the stage's work follows the decision. The split decides what S18's containers build on.

**Needs:** nothing more: S1 to S16 are done.

- [ ] SSH configurations (§6 SSH; Medium)
- [ ] **Remote development over SSH (thin client and remote backend)** (§7 Remote development; High)
- [ ] SSH configurations (§7 Remote development; Medium)
- [ ] WSL2 projects (§7 Remote development; Medium)
- [ ] Port forwarding and reverse port forwarding (§7 Remote development; Medium)

Low gaps placed here by S19 (D-918):

- [ ] Remote development / WSL (§1, L89, Low)
- [ ] SSH configurations and SSH terminal (§1, L247, Low)
- [ ] Rsync and deployment (§1, L251, Low)
- [ ] WSL toolchain (§2, L278, Low)
- [ ] Git from WSL (§4, L645, Low)
- [ ] Predefined sessions in WSL / Dev Container environments (§6, L923, Low)
- [ ] Server access configurations (§6, L962, Low)
- [ ] Remote Host tool window (§6, L963, Low)
- [ ] Upload/download (§6, L964, Low)
- [ ] Upload customization and exclusions (§6, L965, Low)
- [ ] Edit individual remote files (§6, L967, Low)
- [ ] SSH terminal sessions (§6, L972, Low)
- [ ] Run an agent in the cloud (§7, L998, Low)
- [ ] Backend management (§7, L1017, Low)
- [ ] Server-to-client flow (connection links) (§7, L1018, Low)
- [ ] Dev environment providers (§7, L1020, Low)
- [ ] Backend control centre (§7, L1022, Low)
- [ ] Files between local and remote (§7, L1023, Low)
- [ ] Plugins on the remote host and credential storage on the backend (§7, L1024, Low)
- [ ] Fully offline (air-gapped) remote setup (§7, L1025, Low)

### S18. Dev Containers and Docker

**Goal:** Starting a Dev Container from `devcontainer.json` (mounting or cloning the sources), from the welcome screen or a Git repository, on local or remote Docker, and Docker integration with registries.

**Notes:** **Starts with an ADR, and Chris chooses:** how containers are run (the Docker CLI, its API, or the Dev Container CLI) and how much of S17's remote backend they share.

**Needs:** S17's ADR, and whatever of S17 it decides containers rest on.

- [ ] Start a Dev Container from `devcontainer.json`, mounting or cloning the sources (§7 Dev Containers; Medium)
- [ ] Dev Container from the Welcome screen or a Git repository, on local or remote Docker (§7 Dev Containers; Medium)

Low gaps placed here by S19 (D-918):

- [ ] New ▸ Dev Container Config from templates (§7, L1034, Low)
- [ ] `devcontainer.json` editing support (§7, L1035, Low)
- [ ] Docker Compose based containers (several services) (§7, L1036, Low)
- [ ] Git settings and SSH agent forwarded into the container (§7, L1037, Low)
- [ ] Recent Dev Containers and their lifecycle (§7, L1038, Low)
- [ ] Podman support (§7, L1039, Low)
- [ ] Dev Container CLI (`ijdevc`) (§7, L1041, Low)

### Settings sync across machines

- [ ] Settings sync across machines (Backup and Sync) (§1, L152, large): nothing exists; it needs a hosted service, so it starts with a decision for Chris on where settings would be kept

### S20. Updates and distribution

**Goal:** update checks, patch updates and What's New, at the very end (Chris, D-582).

**Notes:** **Starts with an ADR, and Chris chooses** how OxIDE is signed, hosted and updated.

**Needs:** everything else on this roadmap.

- [ ] IDE update checks and What's New (§1 Install, first run and updates; Medium)

## Left partly open by S25 and S26

The gaps these stages closed had parts that were left out, each for the reason its decision gives. They're small and separate:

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

## Later

Not scheduled: one area to loop back to, and two that are Phase 5.

### L1. AI in the editor

**Left for now (Chris, D-582); loop back to it** once the stages are under way. It covers inline and full-line completion, next edit suggestions, AI provider setup and AI commit messages. When it comes back, it starts with an ADR for Chris: which models and providers (local, an API, agents over ACP), and what leaves the machine.

- [ ] Full Line code completion (§3 Code completion; Medium)
- [ ] **Inline code completion (single line and whole block)** (§7 AI: in-editor assistance; High)
- [ ] Next edit suggestions (§7 AI: in-editor assistance; Medium)
- [ ] AI provider setup (subscription, own API keys, local models) (§7 AI: in-editor assistance; Medium)
- [ ] AI commit message generation (§7 AI: in-editor assistance; Medium)

Low gaps placed here by S19 (D-918):

- [ ] ML-ranked completion (§3, L553, Low)
- [ ] Full Line completion (§5, L827, Low)
- [ ] AI Chat with models (no agent needed) (§7, L987, Low)
- [ ] Code insights (§7, L989, Low)

### P5a. Database tools

**Phase 5** (D-527, confirmed in D-582): connections, introspection, the Database tool window, consoles, results and SQL code assistance. It starts with its ADR. S4's syntax-level SQL injection doesn't wait for this.

- [ ] Data sources (connection configurations) (§8 Connecting: data sources, drivers, sessions; Medium)
- [ ] Vendor support (§8 Connecting: data sources, drivers, sessions; Medium)
- [ ] SSH tunnels and SSL (§8 Connecting: data sources, drivers, sessions; Medium)
- [ ] Transactions (§8 Connecting: data sources, drivers, sessions; Medium)
- [ ] Schema introspection (§8 Introspection and metadata; Medium)
- [ ] DDL data sources and mappings (§8 Introspection and metadata; Medium)
- [ ] Database tool window (§8 Database Explorer; Medium)
- [ ] Query consoles (§8 Query console and running SQL; Medium)
- [ ] Query files and attaching SQL files to a data source (§8 Query console and running SQL; Medium)
- [ ] Executing statements (§8 Query console and running SQL; Medium)
- [ ] User parameters (§8 Query console and running SQL; Medium)
- [ ] Result display (§8 Query results; Medium)
- [ ] Schema-aware completion, resolution and inspections (§8 SQL editing; Medium)
- [ ] SQL dialects (§8 SQL editing; Medium)
- [ ] SQL code style and formatter (§8 SQL editing; Medium)
- [ ] Data editor for tables and results (§8 Data editor and viewer; Medium)

Low gaps placed here by S19 (D-918):

- [ ] Database tools (§1, L246, Low)
- [ ] Drivers (§8, L1068, Low)
- [ ] Cloud provider connections (§8, L1070, Low)
- [ ] Connection options (§8, L1071, Low)
- [ ] Sessions (§8, L1073, Low)
- [ ] Connectivity troubleshooting and logs (§8, L1074, Low)
- [ ] Object management (create and modify UI) (§8, L1084, Low)
- [ ] Virtual objects (§8, L1085, Low)
- [ ] Editing object source code (§8, L1086, Low)
- [ ] Default schema and search path (§8, L1087, Low)
- [ ] Query history (§8, L1095, Low)
- [ ] Explain plans and flame graphs (§8, L1096, Low)
- [ ] Cross-database queries (§8, L1097, Low)
- [ ] SQL for MongoDB and DynamoDB queries (§8, L1098, Low)
- [ ] PL/SQL debugger (§8, L1099, Low)
- [ ] Database Output and Services tool windows (§8, L1100, Low)
- [ ] Editing results (§8, L1105, Low)
- [ ] Edit INSERT statements as a table (§8, L1113, Low)
- [ ] Grid features beyond OxIDE's TableView (§8, L1118, Low)
- [ ] Charts and geographic data (§8, L1119, Low)
- [ ] Submitting changes (§8, L1120, Low)
- [ ] Related-row navigation (§8, L1121, Low)
- [ ] MongoDB document editing (§8, L1122, Low)
- [ ] Comparing data (§8, L1123, Low)
- [ ] Export of data and structure (§8, L1133, Low)
- [ ] Data extractors (§8, L1134, Low)
- [ ] Import (§8, L1135, Low)
- [ ] Full dumps and restores (§8, L1136, Low)
- [ ] Database diagrams (§8, L1140, Low)
- [ ] Schema diff and migration (§8, L1144, Low)
- [ ] Agents working with databases (§8, L1148, Low)

### P5b. Plugin marketplace

**Phase 5** (D-527, confirmed in D-582): finding, installing and trusting plugins.

- [ ] Plugin marketplace (browse, search, install, suggested plugins) (§1 Plugins; Medium)

Low gaps placed here by S19 (D-918):

- [ ] Plugin updates (check, notify, auto-update) and update sources (§1, L201, Low)
- [ ] Custom plugin repositories (§1, L204, Low)
