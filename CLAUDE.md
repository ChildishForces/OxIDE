# OxIDE: working rules

OxIDE is a JetBrains-class IDE written entirely in Rust: no webview, no JS, no JVM. What it is, for the people who use it, is in [`README.md`](README.md); how it's built is in [`docs/contributing/architecture.md`](docs/contributing/architecture.md); what's still to come, and the direction, is in [`ROADMAP.md`](ROADMAP.md). Phase 0 (its results: [`docs/phase0-report.md`](docs/phase0-report.md)), Phase 1 and most of the stages closing the gaps to RustRover are done; work goes on in pull requests to `main`, one per piece of work, on what `ROADMAP.md` has. Every language-specific feature lives in its language's crate (D-070, ADR 0021).

These rules apply to anyone (human or agent) working in this repo.

## Process

- **Log every non-trivial decision** as a file of its own in [`docs/decisions/`](docs/decisions/README.md): `D-<unix epoch>.md` (`date +%s`), copied from [`template.md`](docs/decisions/template.md), saying what was decided, why, and when to revisit. Set `decided-by: maintainer` for decisions the maintainers made. Superseding a decision is a new file that lists the old id in `supersedes` (the old file's `status` becomes `superseded by D-…`), not a rewrite of the old one (D-1797012660).
- **The rules that hold today, area by area, are in [`docs/contributing/`](docs/contributing/README.md)**, collated from the old `D-001`…`D-1164` log; an old `D-NNN` cited in the code is found by searching there. Read the guide for the area you're changing, and when a decision adds or changes a rule, update its guide in the same PR.
- **Big, hard-to-reverse choices get an ADR** in [`docs/adr/`](docs/adr/). Present options with a recommendation and **let the maintainers decide**: framework models, licensing, platform priorities, anything user-visible in product direction. Don't pick these yourself.
- **Ask when a decision is genuinely the maintainers'.** Otherwise choose a sensible default, log it, and keep going.
- **What's left to build is in [`ROADMAP.md`](ROADMAP.md), and only that** (D-1100), except the plugin API's, which is in [`docs/plugin-roadmap.md`](docs/plugin-roadmap.md) (maintainer, D-1797524143). Work their items as they say, remove each one in the commit that finishes it, and add new open work there, not in a plan file of its own.
- **Docs file names:** UPPERCASE at the repository's root (`README.md`, `ROADMAP.md`, `CLAUDE.md`), lowercase with hyphens in `docs/` (maintainer, D-1037), except the decisions' `D-<unix epoch>.md` (D-1797012660).
- **Report honestly.** Give measured numbers, say what you couldn't verify and why, and include results that didn't go as hoped (see D-047).
- **Finish what you start (maintainer, D-630).** A feature is done when all of it works as its reference (RustRover, IntelliJ) does, not when the main path works. Don't end a task with a "Not done" list of parts you could have built: build them. Leave something out only when it's genuinely blocked (it needs a decision that is the maintainer's, a tool or service that isn't available, or it belongs to a separate roadmap stage), and say which and why.

## Git

- **Every change reaches `main` through a pull request, and each distinct piece of work is its own PR (maintainer, D-1145).** A piece of work is anything a release's notes would list on its own: a feature, a fix, a small change. Release notes are made from the PRs, so a PR that bundles unrelated work hides it.
- **Split as you go.** When one session deals with several things, each gets its own branch and PR; don't pile them onto one branch. Finish and commit one piece on its branch before starting the next on a new branch. Something found along the way that is a separate fix gets its own branch too, not a line in the current PR. Work that needs an unmerged PR branches from that PR's branch, and its PR says so.
- **Branch from the latest `main`:** `git fetch origin && git switch -c <short-name> origin/main`, named for the work (`tool-window-sizes`, `fix-thai-wrapping`). Commit at each working milestone on it.
- **Push the branch and open its PR** (`git push -u origin <branch>`, `gh pr create --base main`). The title is a Conventional Commit's header that reads as a release note: `type(scope): what a user gets` (`feat`, `fix`, `docs`, `perf`, `refactor`, `test`, `build`, `ci`, `chore`, `style`, `revert`; scope and `!` optional; user, D-1153), checked by the PR Title workflow and `cargo xtask pr-title`; the body follows `.github/pull_request_template.md` (D-1155): what changed and why, what was checked and measured, what wasn't, and the decisions' ids. **A PR that changes UI carries a screenshot, or a short video when a still can't show the change** (motion, a gesture, steps; maintainer, D-1797451216): attach it with `gh pr create --attach FILE` or `gh pr edit --attach FILE`, never by committing it. A follow-up to an open PR is a commit on its branch.
- **Never commit or push to `main`, never merge a PR, and never force-push a branch with an open PR** without being asked: the maintainers review and merge. **Never comment `/merge` on a PR**: from your `gh`, it is the maintainer's own command and merges (D-1797945764). The phase branches (`phase-0`, `phase-1`, `phase-4`, `phase-5`) are kept as they ended.
- Do not end commit messages with the co-author line from your harness instructions.
- **Before every commit** (the PR Checks workflow runs the same on every pull request, D-1153):
  ```sh
  cargo fmt --all
  cargo clippy --workspace --release --all-targets   # must be zero warnings
  cargo test --workspace
  ```
  If you touched UI drawing or damage, also run the relevant `--verify-partial` (see Verification).

## Licensing and dependencies

- **License: Apache-2.0** (maintainer, D-1101, superseding D-002). The text is in `LICENSE`, attributions in `NOTICE`; crates declare `license = "Apache-2.0"` (the workspace's, through `license.workspace = true`) and stay `publish = false`. A new dependency must be Apache-2.0-compatible (permissive, or MPL-2.0's file-level copyleft); never GPL or AGPL.
- **Third-party notices (D-1102, D-1103, D-1106):** the app's `THIRD-PARTY-NOTICES.txt` gives the license of everything OxIDE ships that isn't its own: the crates the binary links, the script engine's, and every `LICENSE*`/`NOTICE*`/`COPYING*` file under `crates/`. `cargo xtask app` writes it (`cargo xtask notices`, D-1130) as it assembles the app (locally and on CI), so it isn't kept in the repository. Anything bundled from another project keeps its license file beside it, so the notices find it.
- **Porting from IntelliJ CE (Apache-2.0) or `intellij-rust` (MIT) is allowed.** Keep their license and NOTICE text with the ported code and mark it as modified.
- **Pure Rust.** A C/C++ dependency (e.g. Skia) needs a decision entry first. Platform bindings (objc2, etc.) are fine. Approved exceptions: native Linux menus (GTK/KDE via muda, D-057), fontconfig on Linux (D-071), `ring` as rustls's crypto provider in `oxide-net`, OxIDE's one HTTP client (D-766, D-767; make HTTP requests through it, never a `curl` process), and tree-sitter: its runtime in `oxide-syntax`, each grammar crate in its language crate (D-072, D-077, ADR 0006), or, where a grammar's crate links another tree-sitter or the grammar needs OxIDE's changes, its generated parser vendored in the language crate's `grammar/` and built by its `build.rs` with `cc` (D-400; patched, with the modified `grammar.js` and a patch beside it: D-483).
- **macOS first, cross-platform by construction** (D-003). Only add dependencies that also support Windows and Linux. Put platform-specific code behind `cfg` in a `platform` module, with no-ops elsewhere.
- **MSRV is 1.97** for the workspace (wasmtime, for plugins; D-378).
- **rust-analyzer runs out of process, over LSP** (the user's rustup binary; D-065). Don't add `ra_ap_*` to product crates.

### Languages and their tooling (D-070, ADR 0006, ADR 0021)

- **Platform crates never name a language or tool.** No `rust`, `cargo`, `rust-analyzer` or `claude` in `oxide-ui`, `oxide-editor`, `oxide-lsp`, `oxide-acp`, `oxide-syntax` or the workbench. Coding agents are contributions too (`oxide-agent-<name>`, ADR 0014).
- **One crate per language, its tooling included** (ADR 0021). A **language** (`oxide-lang-<name>`, `oxide_workbench::language::Language`) is always active and contributes grammars and queries, scopes and symbols, source file icons, its language server, its debug adapter, runnables and **run configuration templates** (types such as Cargo; ADR 0011). Its **tooling** is one or more **profiles** (`oxide_workbench::profile::LanguageProfile`, in `src/tooling/<name>/`, offered by `Language::profiles`): each is active only when it detects the project, and contributes tool windows, project sync, actions, excluded folders, project-file icons and server settings (merged over the language's). A build tool serving several languages lives in its main one (Gradle and Maven in Java's, .NET in C#'s), and the others name it in `Language::requires`.
- **Language crates run tools only in their run configuration templates and their tooling:** processes and build-tool commands only in `src/run.rs` (D-174) and `src/tooling/`; everything else stays tool-free.
- **Registries stay dynamic:** switching profile removes one set of contributions and adds another. Rust is first, TypeScript next.
- `tests/profile_boundary.rs` in `oxide-workbench` fails the build if a platform crate names a language or tool, or a language crate runs tools outside `src/run.rs` and `src/tooling/`.

### Syntax highlighting (`oxide-syntax`, D-077)

- **Parsing never blocks typing:** files over 5,000 lines parse on the syntax thread; smaller ones parse when they open (colours on the first frame) if that fits in 16 ms, else on the syntax thread too (D-209). Local edits are applied to the UI's tree with `Tree::edit` until the re-parse lands.
- **The editor pulls styles** (colour, bold, italic, underline, strikethrough) for the rows it draws (`LineStyles`); a finished parse repaints only the rows it changed.
- **Layers merge, they don't replace:** grammar, then injections, then semantic tokens. A capture whose style has no colour keeps the colour below it (`Highlight::over`).
- **Highlight queries are curated per language** (standard `.scm`, upstream credited), and the **first** pattern that captures a node wins (tree-sitter-highlight's rule): put specific patterns before generic ones.
- **Injections are layers** (D-080): a grammar's `injections.scm` (tree-sitter conventions plus Helix's `include-unnamed-children`) yields injected trees parsed on the syntax thread. A keystroke re-matches only the region around the edit and re-parses only layers whose text changed. Layers after an edit move lazily (no `Tree::edit` on the UI thread for thousands of layers); highlight through `Injection::delta`. Grammars name the languages they answer to (`GrammarContribution::names`).
- **Capture names map to theme colours** in the workbench (`syntax_theme`), falling back by prefix.

### Language servers (`oxide-lsp`, D-068)

- **The UI thread never waits on a server.** Send through `LspClient` (it only queues) and handle results as `LspEvent`s in `wake`.
- **Apply results only to the state they were computed for:** diagnostics for the document version on screen, completions for the same caret and version. Cancel superseded requests.
- **Send edits incrementally** from `Buffer::take_changes`; never resend the whole file on each keystroke.
- **Pull diagnostics** (`pull_diagnostics`) after changes; rust-analyzer doesn't push them after edits.

## Repository layout

| Path | Contents |
|---|---|
| `crates/` | Product crates. Platform: `oxide-render`, `oxide-ui` (incl. `kit`), `oxide-text`, `oxide-editor`, `oxide-lsp`, `oxide-acp` (coding agents' protocol, ADR 0014), `oxide-syntax`, `oxide-terminal`, `oxide-vcs` (what the workbench asks of any version control system, ADR 0027), `oxide-git` (Git, its first provider), `oxide-vcs-lore` (Lore, its second, through the user's `lore`; added by the app, never named by the workbench), `oxide-vcs-jj` (Jujutsu, its third, through the user's `jj`; the same), `oxide-dap`, `oxide-index` (Find in Files' trigram index), `oxide-net` (the HTTP client, D-767), `oxide-update` (updates' signed feeds, ADR 0024), `oxide-voice` (voice input: the microphone and Whisper, D-939), `oxide-companion-proto` (the mobile companion's protocol, shared with its app: TLS with pinned keys, frames, messages, pairing, signed acts; ADR 0026), `oxide-companion` (its Mac side: the listener, pairing, the paired devices, limits, revocation, the audit log), `oxide-workbench`, `oxide-plugins` (the plugin loader, ADR 0018). Languages: `oxide-lang-rust`, `oxide-lang-markdown`, `oxide-lang-css` (CSS, SCSS and LESS), `oxide-lang-json`, `oxide-lang-toml`, `oxide-lang-yaml`, `oxide-lang-swift`, `oxide-lang-xml`, `oxide-lang-typescript` (JS, JSX, TS and TSX), `oxide-lang-mermaid` (diagrams in documents), `oxide-lang-plantuml` (PlantUML diagrams, drawn by PlantUML's jar with Java), `oxide-lang-csv` (CSV and TSV as tables), `oxide-lang-bash` (shell scripts), `oxide-lang-wit` (WIT, the plugin interface's language), `oxide-lang-config` (INI and git config, properties and `.env`, EditorConfig, ignore files), `oxide-lang-docker` (Dockerfiles), `oxide-lang-make` (Makefiles), `oxide-lang-diff` (patches), `oxide-lang-just` (justfiles), `oxide-lang-html`, `oxide-lang-c` (C and C++), `oxide-lang-proto` (Protocol Buffers), `oxide-lang-graphql`, `oxide-lang-sql`, `oxide-lang-python`, `oxide-lang-web` (Svelte, Vue and Astro), `oxide-lang-shaders` (WGSL, GLSL and Metal), `oxide-lang-go` (Go, go.mod, go.sum, go.work), `oxide-lang-lua`, `oxide-lang-ruby`, `oxide-lang-starlark` (Starlark and Bazel's files), `oxide-lang-rst` (reStructuredText), `oxide-lang-powershell`, `oxide-lang-batch` (Windows batch files), `oxide-lang-perl`, `oxide-lang-http` (`.http` request files), `oxide-lang-regex` (regular expressions, injected into other languages' patterns), `oxide-lang-hcl` (HCL, Terraform and OpenTofu), `oxide-lang-nix`, `oxide-lang-csharp` (C#, Roslyn's server, .NET's tooling), `oxide-lang-java` (Java, the machine's JDKs, Gradle's and Maven's tooling), `oxide-lang-kotlin` (Kotlin, Gradle's Kotlin scripts), `oxide-lang-groovy` (Groovy, Gradle's Groovy scripts, Jenkinsfiles). Tooling (ADR 0021, in each language's `src/tooling/`): Rust's (Cargo), Swift's (SwiftPM and Xcode), TypeScript's (the engine: Node, Bun or Deno), Go's (modules and workspaces), Python's (environments and packages: uv, Poetry, pip), C#'s (`dotnet`: .NET solutions, projects and NuGet packages), Java's (`gradle` and `maven`: builds, tasks and goals, dependencies; Kotlin and Groovy require Java). Agents: `oxide-agent-claude`, `oxide-agent-codex`, `oxide-agent-gemini`, `oxide-agent-opencode`. Keymaps: `oxide-keymaps` (other editors' keymaps, ported from IntelliJ Community's by its `generate.py`; D-902). Import Settings: `oxide-import` (VS Code's and JetBrains IDEs' settings read as OxIDE's; D-903). App: `oxide-app` (the `oxide` binary) |
| `apps/` | The mobile companion's apps (ADR 0026): `core` (`oxide-companion-client`, the phone's Rust core: pairing, the connection, signed acts, bound to Swift and Kotlin through UniFFI), `ios` (the SwiftUI app, for iPhone and iPad; its Xcode project builds the core with `cargo xtask ios-core`; generated bindings and frameworks in its ignored `Generated/`; D-1797218024), `android` (the Jetpack Compose app, for phones and tablets; its Gradle build runs `cargo xtask android-core`, into its ignored `Generated/`; D-1798764008). What one app does, the other does (D-1798764009) |
| `spikes/` | Experiments that measure and verify things. Each has a README |
| `servers/` | Language servers OxIDE builds in another language and ships prebuilt: `intellij-lsp` (Kotlin, an IntelliJ Community plugin serving Java; its jar in `dist/`, rebuilt by its `build.sh` when its sources change, which a test checks; ADR 0019, D-463) |
| `plugins/` | Example plugins (ADR 0018): `lang-zig` (a language pack), `text-tools` (a component, built for `wasm32-wasip2` in its own workspace). How to write one: [`docs/plugins.md`](docs/plugins.md) |
| `site/` | The website (ADR 0029): a workspace of its own (React pages and a Rust server, with ossido), never part of the app's build. Its documentation and download come from the newest release and aren't committed; [`site/README.md`](site/README.md) |
| `wit/` | The plugin interface (`oxide:plugin`) |
| `fixtures/` | Sample projects to measure against (e.g. `axum-service`), each its own Cargo workspace, excluded from ours |
| `xtask/` | Build and release tasks, the same locally and on CI (`cargo xtask help`; D-1130): the macOS app and DMG, the iOS companion's Rust core and its App Store build, the Android companion's core, the third-party notices, the version, the update feeds. Put a new CI or release task here, in Rust, not in a script or a workflow's shell |
| `tools/` | Helper scripts for measurements (e.g. `coretext-sample.js`, the native text reference), `docs-screenshots/`, which takes the documentation's screenshots (D-1045), and `ide-bench/`, which measures the website's IDE benchmarks |
| `docs/` | `decisions/` (one file per decision), `contributing/` (the guides), `adr/`, and how-it-works docs |

**Keep the how-it-works docs current when you change the code they describe:**
- [`rendering.md`](docs/rendering.md): the renderer;
- [`ui-kit.md`](docs/ui-kit.md): the widget framework, including declarative views;
- [`ui.md`](docs/ui.md): the host, IME and the tree;
- [`core.md`](docs/core.md): salsa, threading and language servers;
- [`workbench.md`](docs/workbench.md): the IDE frame, tool windows, editor tabs and the app.
- [`plugins.md`](docs/plugins.md): writing a plugin (the manifest, grammars, queries, components).

**Keep the user documentation current too** (D-431): a change users can see updates its page, and retakes the screenshots that show it (`python3 tools/docs-screenshots/shoot.py NAME`; look at them before committing; D-1045). The platform's pages are in `crates/oxide-workbench/src/docs/pages/` and name no language or tool; a profile's are in its crate's `docs/`. Write keys as `{{action:id}}` or `{{keys:id}}`, never typed, and link pages as `doc:id#section`. The Help ▸ OxIDE Documentation window and agents (`docs_search`, `oxide mcp`) read them. Reference pages (actions, settings, languages, run types) are generated.

## Architecture rules

### Rendering (`oxide-render`)

- **Coordinate spaces:** UI code works in **logical px**, while glyph sprites and scissors use **physical px**. Snap anything that must be pixel-exact (baselines, scroll offsets) to device pixels.
- **Two primitives only:** instanced SDF quads and atlas glyph sprites, plus the backdrop blur effect (D-138). A new primitive follows the recipe in `rendering.md` §9.
- **Blend in sRGB space:** the surface format is non-sRGB (D-009).
- **Text weight is matched to the platform** via `GlyphRendering` (macOS: unhinted, 0.125 logical px dilation, D-069). Re-measure with `text-sample` vs `tools/coretext-sample.js` before changing rasterization.

### UI (`oxide-ui::kit`, ADR 0001)

The framework is AppKit-style retained widgets, chosen by the maintainer. A SwiftUI-style declarative layer for simple views may come later.

**Colours (ADR 0017, D-339):**
- **Colours come from the theme:** draw with a token (`theme::UI_TEXT.get()`), never a `Color::hex` literal. A new colour is a new key in `theme/tokens.rs` with a value in both `themes/dark.toml` and `light.toml`.
- **A colour a widget keeps is a `theme::Paint`** (builders take `impl Into<Paint>`; pass the token, not `.get()`), and caches of themed drawing are keyed by the colour or cleared in `Widget::theme_changed`, so a live theme switch reaches them.

**Motion (D-430):**
- **Motion comes from tokens:** take a duration, easing, spring or frame interval from `theme::motion` by what moves (`FADE` with `EASE_FADE`, `FOCUS`, `SPRING_SLIDE`), never a number in place; a new role gets a token (and a row in `motion::CATALOGUE`, which the kitchen sink's Foundations ▸ Motion shows). Debounces, polling and I/O timeouts aren't motion. Honour `motion::instant()` (verifiers' `focus::set_instant`): changes take effect at once.

**Drawing and damage:**
- **Invalidate the minimum.** Prefer `set_needs_display_in(rect)` over `set_needs_display()`.
- **Layout is incremental (D-366).** A widget whose size may have changed must be reached through `tree.get_mut` (measured again), or ask with `set_needs_layout()` (everything laid out again); a widget whose own state changes its size (a field gaining a line) calls `cx.set_needs_measure()` (D-407). Changing what `measure` returns through `get_mut_quiet` or shared state alone leaves a stale layout; `OXIDE_VERIFY_LAYOUT=panic` catches it.
- **Skip work outside the damage.** Quads and glyphs outside the frame's damage rects are dropped by the scene (D-366); a big widget can ask `cx.scene.shows(area)` before working out what it would draw there. Only skip pure drawing, never state a later frame or a hit test needs.
- **Scroll with `scroll_rect`** (`scrollRect:by:`), never by repainting everything.
- **Widgets redraw their own focus indication** on `FocusGained`/`FocusLost`; the tree doesn't do it for you.
- **Focusable controls show focus with `kit::focus::FocusBorder`** (D-276): a 1 px grey border at rest, 2 px `#3771e1` focused, eased over 120 ms, drawn inside the bounds. A frame around a field uses `Panel::focus_frame()`. Content views (editor, lists, trees, terminal) show focus through their selection and caret instead.
- **Draw only inside `cx.bounds()`**, or inside the `overdraw()` margin you declare (focus rings, shadows). Clipping and culling use that margin.
- **Avoid full-height or full-width damage strips.** They merge with every row repaint; use separate columns.
- **Scroll offsets must be whole device pixels**, or blits won't match a fresh render.
- **A scrolled (blitted) rect must hold only scrolling content:** keep it clear of rounded corners, borders and anything fixed, or the blit carries them along (D-081, D-085). Islands' corners are the exception: `scroll_rect` repaints any island corner a blit touches (D-108), so content in an island may scroll under them.
- **Change snapshots must cover everything drawing depends on.** If a widget diffs a "view state" to decide what to repaint, include every input to its drawing (the caret's offset, not just its line; D-067).
- **Verifiers need the smallest steps too:** one character, one row, one pixel, not just big jumps. A bug that repaints nothing for small moves hides behind other damage (D-067).

**Keys (ADR 0002):**
- **Commands are actions.** Bind keys in the `Keymap` (IntelliJ macOS defaults) and handle them in `Widget::perform` / `validate`. Raw `Event::KeyDown` is only for inserting text.
- **Test key behaviour by sending actions** (`tree.perform_action(&actions::MOVE_DOWN)`): winit's `KeyEvent` can't be constructed in tests.
- **Don't take IntelliJ's shortcuts for anything else** (e.g. `cmd+shift+f` is Find in Path).
- **Menu items are actions** (D-057): give a new command a title in the `ActionRegistry`, keys in the `Keymap`, and a place in the `MenuBar`. Never bind a plain key (no Cmd/Ctrl) as a menu key equivalent.

**Declarative views (ADR 0003):**
- **Use `kit::view` for forms, dialogs and settings;** keep big, hand-tuned widgets (editor, trees, long lists) imperative.
- **Call `cx.state(..)` unconditionally and in the same order** on every body run.
- **A view's `rebuild` calls only the setters for what changed,** and setters invalidate only their widget. New widgets used declaratively need such setters.
- **After simulating input in tests or verifiers, call `view::flush(&mut tree)`** (as `KitWindow` does).

**Text (D-938, D-1063):**
- **Write UI text and the user documentation in American English** (`color`, `organize`, `canceled`); English (UK) respells it word by word. Comments may be in any English. `tests/american_spelling.rs` fails on a British spelling in a string literal outside tests or in the documentation's prose.

**Input and accessibility:**
- **Every widget fills in `accessibility()`.** Virtualized widgets expose rows near the viewport as virtual children.
- **A widget never sets the mouse cursor:** it answers `Widget::mouse_cursor` (`Text` over selectable text and inputs, `Pointer` over links, `None` over proper buttons), and the tree sets it (D-1798054933).
- **Text-accepting widgets** return `accepts_text_input() = true` and an `ime_cursor_rect()`.

**Energy:**
- **An idle window draws no frames:** any frame makes macOS's GPU driver hold about 390 MB. Draw carets with `DrawCx::caret`, and never invalidate or lay out for a poll that found nothing new (ADR 0030).
- **Idle must stay near 0% CPU.** Use timed redraws (`set_needs_display_at` / `_in_at`), never polling animations.
- **Never call `request_redraw()` from `about_to_wait` to wait for something.** It spins at 100% CPU (D-046).
- **The workbench's `will_draw` runs every frame:** nothing in it may ask the system anything (the disk, a process's state) or do work that grows with the project unless something changed (D-367). Key such work by what it depends on, or do it on a wake.

### Core and analysis (salsa, D-029 to D-042)

- **Threading:**
  - the UI thread never runs salsa queries or applies edits to the database;
  - an analysis thread owns the database;
  - workers run queries on snapshots (D-033);
  - drop every snapshot (ours or rust-analyzer's `Analysis`) before applying a change: a write waits for all of them, so a held one deadlocks (D-063).
- **Cancellation:**
  - long loops that call no queries must call `db.unwind_if_revision_cancelled()`;
  - never let `Cancelled` escape a rayon iterator: catch it per item and use `try_reduce` (D-032).
- **Query design:**
  - keep positions (lines, offsets) out of queries with many dependents; use stable item IDs (D-031);
  - library inputs get `Durability::HIGH`, and library-side queries must read **nothing** low-durability (D-041);
  - identifier interning is immortal (D-042).

### Plugins (D-043, ADR 0018)

- **One language API, two loaders:** a plugin's language becomes the same `LanguageContributions` a built-in one makes (`oxide_plugins::PluginLanguage`). A new contribution goes into `LanguageContributions` first, then into the manifest or WIT when plugins need it.
- **Plugin grammars are WASM** (`oxide_syntax::load_wasm_language`); every parser comes from `wasm::parser_for`, which gives it a `WasmStore` when it needs one.

- **Plugins are WASM components** described in WIT, run on wasmtime, each with its own `Store`, no filesystem or network access, and an epoch deadline.
- **Calls run on worker threads.** Never reuse an instance that has trapped.

## Performance budgets

- **120 Hz:** a frame is 8.33 ms, and CPU per frame should stay well under it.
- **Idle:** about 0% CPU, or about 0.7% with a blinking caret (D-040/D-047).
- **Startup:** under 1 s to a usable window.
- **Analysis:** an edit must never block typing. Open-file results should arrive within a few ms.
- **Measure before and after** performance work, and put the numbers in the decision.

## Verification

- **Unit tests** live next to the code; run them with `cargo test --workspace`.
- **Pixel-exact damage checks.** Each one compares partial redraws, including blits, with full redraws; any differing pixel is a bug.
  ```sh
  cargo run --release -p editor-spike -- --verify-partial
  cargo run --release -p ui-spike     -- --verify-partial
  cargo run --release -p kit-spike    -- --verify-partial
  ```
- **Visual checks:** `--snapshot out.png` renders a headless PNG; read it to check visually. `OXIDE_SNAPSHOT_WAIT=secs` keeps running frames and wakes that long first (e.g. for language server results; scripted input starts halfway through it); `OXIDE_SNAPSHOT_SIZE=WxH` sets a project window's size in logical px (default 1400x900); `OXIDE_SNAPSHOT_INPUT="action:ide.gotoClass;text:Todo;wait:500;action:insertNewline"` drives it from halfway through (menu actions, typed text, `click:x,y` and `rclick:x,y` in logical px, `move:x,y`, `press:x,y` and `release:x,y` for a drag's halves (with `move` between), `scroll:x,y,dy` for a trackpad scroll of `dy` px at x,y, `drop:x,y,path` for a file dropped from another app (`hover:x,y,path` for one held there, `hover:` for it leaving), `menukey:<action>` for a menu item fired by its key equivalent (D-851), `key:cmd+k` for a key pressed, through the keymap (two-stroke shortcuts too, D-901), `blur`/`focus` for the window going to the background and back, pauses; all within `OXIDE_SNAPSHOT_WAIT`). Another top-level window opened meanwhile (a project, the welcome screen; ADR 0022) is written to `<name>-top-<id>.png`, and script steps go to the newest. Overlays (menus, popups, tooltips) are drawn in the snapshot's window, as in-window overlays; `OXIDE_OVERLAY_WINDOWS=1` puts them in windows of their own as a live run does (D-427), each also written to `<name>-window-<id>.png`. `OXIDE_SNAPSHOT_SCALE=2` draws at that scale whatever the screen's (D-1064); `OXIDE_SNAPSHOT_FRAMES=dir` also saves the first window's frames for a video, from the input's start (or `OXIDE_SNAPSHOT_FRAMES_FROM` seconds in) to the wait's end, `OXIDE_SNAPSHOT_FPS` a second (30), with `frames.txt` giving each frame's time (D-1064). Snapshots don't read or write the remembered workspace state (D-105) unless `OXIDE_STATE_DIR=dir` points them at a state folder of their own (never the real one). `OXIDE_VERIFY_PNG_DIR=dir` saves each verifier step's frame (editor-spike, kit-spike, ui-spike); `OXIDE_VERIFY_DAMAGE=1` prints kit-spike's and editor-spike's damage rects.
- **UI kitchen sink and style guide:** `cargo run --release -p oxide-ui --example kitchen-sink [-- --story Tabs] [--light] [--snapshot out.png]` shows the foundations (colour, type, icons, spacing) and every reusable `oxide-ui` widget with what it's for, a playground of its options with the code that makes it, its variants and do's and don'ts, under a live Dark/Light switch (D-369, D-399). In OxIDE itself it's the shared run configuration **UI Kitchen Sink** (`.oxide/run.toml`). A new reusable widget gets a page there (`ui-kit.md`, "The kitchen sink and style guide").
- **Layout check:** `OXIDE_VERIFY_LAYOUT=1` (any app, tests and verifiers too) lays everything out again from nothing after each incremental layout and prints `layout mismatch: …` for any widget that differs; `=panic` panics instead. Overlays' own layouts aren't compared. Run the tests with it after touching layout or a widget's `measure`.
- **Action log:** `OXIDE_LOG_ACTIONS=1` prints every raw key event, keystroke, menu choice and action performed (and whether it was handled). Drive a live window with `osascript`: `click menu item` targets the spike's process and is safe.
- **Live typing tests go into a temporary copy, never `fixtures/` directly:** the workbench autosaves on quit, on switching apps and on closing a tab (D-076).
- **Never send System Events `keystroke`/`key code` without checking the frontmost app first.** Keystrokes go to whatever is frontmost, which may be your own work (it happened once, D-060). Prefer menu clicks; if keys are needed, assert `name of first process whose frontmost is true` is the spike immediately before each one.
- **Stalls and input lag:** `OXIDE_TRACE_STALLS=1` reports any UI-thread callback, swapchain wait or accessibility update over 20 ms, any input (key/mouse **press**) that takes over 25 ms to reach the screen, and an input → present summary at exit. It also names what's slow: a frame's update or paint over 8 ms by phase, a workbench `will_draw`/`wake` step over 2 ms, and a widget's `draw` over 4 ms, and the startup's steps (`startup: … at N ms`). `OXIDE_TRACE_FRAMES=1` logs every step (input, redraw request, frame and damage, present, timers, wakes) with timestamps.
- **Step costs:** `OXIDE_TRACE_STEPS=1` prints, every 600 frames, the mean and worst time of each step of the workbench's per-frame work (`will_draw`, `wake`), costliest first: for finding what a frame spends when nothing is slow enough for `OXIDE_TRACE_STALLS`.
- **Opened URLs:** `OXIDE_OPEN_URLS_TO=file` writes each web page OxIDE would open in the browser (External Documentation, links in popups) to `file`, a line each, instead of opening it (D-605).
- **Start actions:** `OXIDE_START_ACTIONS=ide.findInPath` performs those actions once, a second after a live window first draws (open a popup or window to `screencapture` it without clicking).
- **Action bench:** `OXIDE_BENCH_ACTIONS=moveRight,moveLeft OXIDE_BENCH_SECS=5` (any `KitWindow` app) performs those actions one per frame through the key path and prints frame stats plus a per-phase breakdown. `scroll:24` in the list is a trackpad's precise scroll of 24 px at the window's centre instead of an action (a secondary window's when one is open: the one with the keys, else the newest); `resize:300` narrows and widens the window 1 px a frame over 300 px (a live resize; the same window `scroll:` goes to). `OXIDE_BENCH_DELAY=secs` waits before the first step (e.g. for `OXIDE_START_ACTIONS` to fill the window). Scripted input in snapshots runs within `OXIDE_SNAPSHOT_WAIT`: steps past it are dropped silently. `editor-spike --bench-drag` times drag selection headlessly.
- **Animation soak:** `editor-spike --bench-slide SECS` scrolls a 100k-line file every frame while the Project tool window slides every 0.75 s; it excludes a 1.5 s launch warm-up and reports it separately.
- **Benchmarks:**
  - `render-spike --bench`
  - `ui-spike --bench-headless`
  - `core-spike`

## Environment gotchas

- **Screen locked:** when the Mac's screen is locked, every window is occluded and windowed benchmarks present no frames. Use the headless benchmarks and snapshots instead. Check with:
  ```sh
  ioreg -n Root -d1 -a | grep -A1 ScreenIsLocked
  ```
- **Window focus:** a window launched from a shell may need `focus_window()` to be considered visible.
- **WASM target:** `wasm32-wasip2` is installed via rustup for plugins.
- **`screencapture`** works only when screen recording is permitted and the screen is unlocked.
- **Scripted edits must check their anchor.** When editing files with scripts (e.g. Python string replacement), assert the anchor text exists. rustfmt reflows code, and a silently skipped replacement has caused two real bugs (D-052).
- **Rebuild after host changes:** after changing `oxide-ui`'s host, rebuild **all** binaries (`cargo build --release --workspace`). Stale spikes keep old bugs.
