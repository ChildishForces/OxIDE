# OxIDE — Realistic Plan for a Pure-Rust, JetBrains-Class IDE

## Context
The user contributes to OpenIDEA (Tauri + React) and wants an IDE that is a near-total clone of IntelliJ IDEA, but written entirely in Rust: no webview, no JS, no JVM. The repo (`/Users/chris/Development/OxIDE`) is empty with no commits. This document plans scope, architecture, phasing and how big the job really is. It is not an implementation spec.

---

## 1. The honest framing

IntelliJ is two products sharing one codebase:
1. **The Platform** (`platform/` in intellij-community): editor, VFS, PSI framework, indexing, project model, actions, tool windows, settings, VCS, debugger framework, run configurations, plugins, UI toolkit. It is big, but it is ordinary engineering, and Rust has good building blocks for most of it.
2. **The language intelligence** (`java/`, `plugins/kotlin`, `plugins/groovy`, etc.): PSI for each language, type resolution, roughly 1000+ Java inspections, 100+ refactorings, completion ranking, and Maven/Gradle import. **This is where the 20+ years and thousands of engineer-years went.** It is the reason people pay for JetBrains, and it cannot be cloned quickly.

**Realistic sizing (order of magnitude):**
| Target | Effort |
|---|---|
| Fast, usable LSP-based editor with JB look and keymap (Zed/Lapce tier) | 1–3 experienced devs, 1–2 years |
| Platform parity with IntelliJ (no deep language support) | 5–10 devs, 3–5 years |
| JetBrains-class intelligence for **one** language | another 5–15 devs, 3–5+ years per language |
| "Total clone" of IDEA CE | not achievable by a small team. Plan around a narrower, focused goal. |

**Recommended strategy:** build a native Rust platform shaped like IntelliJ, cover languages through **LSP/DAP** (ecosystem breadth), and build a **native deep-intelligence stack for one flagship language**. The flagship language is the differentiator. Rust itself is the natural choice: rust-analyzer's crates (`ra_ap_*`) can be embedded in-process instead of used over LSP.

---

## 2. Architecture layers (mapped to IntelliJ CE modules)

### 2.1 Foundations
- **Application/Project/Module service container and lifecycle.** IntelliJ equivalents: `platform/core-api`, `ComponentManager`, extension points. Rust approach: a typed service registry plus an extension-point registry. Keep it simple, with no DI magic.
- **Threading model.** IntelliJ uses a read/write lock, EDT, background tasks and cancellation (`ProgressManager`). Rust: snapshot-based reads (immutable/persistent data structures) instead of a global RW lock, plus a UI thread, a tokio/rayon worker pool and cooperative cancellation tokens. **This is the single most important early design decision.**
- **Incremental computation engine.** IntelliJ's PSI caches and `CachedValue` are approximated by **salsa** (used by rust-analyzer). All derived data (parse trees, resolution, diagnostics) should flow through it.

### 2.2 Virtual File System & project model
- VFS with persistent snapshot, change events, file watching (`notify`), jars/archives as virtual filesystems, encoding detection. IntelliJ: `platform/core-impl/vfs`, `platform/platform-impl/.../newvfs`.
- Project model: modules, content roots, source/test/resource roots, SDKs, libraries, facets. IntelliJ: `platform/workspace/storage` (the newer "workspace model"). It is worth copying because it is already an entity-store design.
- Project config persistence (`.idea/` compatibility is optional but attractive for migration).

### 2.3 Text & editor core
- Rope buffer (`ropey`, or a Zed-style SumTree), undo/redo with command grouping, multi-caret, soft-wrap, folding, inlays, inlay hints, gutter icons, range highlighters/markup model, document ↔ PSI sync.
- IntelliJ: `platform/editor-ui-api`, `editor-ui-ex`, `EditorImpl`, `MarkupModel`, `FoldingModel`, `InlayModel`.
- Performance targets: 60–120 fps scrolling, <16 ms keystroke latency, and files of 100k+ lines.

### 2.4 Syntax trees / "PSI"
- Generic lossless syntax-tree framework: **rowan** (red/green trees) is the closest analogue to PSI/AST. **tree-sitter** gives broad, cheap highlighting/folding/structure for dozens of languages.
- PSI-like layer over the tree: references, declarations, `navigate`, stub trees for indexing.
- IntelliJ: `platform/core-api/psi`, `lang-api`, `lang-impl`, stub indexes.

### 2.5 Indexing
- File-based indices plus stub indices, "dumb mode" (features degrade while indexing), and shared/prebuilt indexes for SDKs and libraries.
- Rust: custom on-disk indices (memory-mapped, e.g. via `heed`/LMDB or `redb`), and `tantivy` for full-text "Find in Files".
- IntelliJ: `platform/indexing-api`, `indexing-impl`, `DumbService`.

### 2.6 Language-feature framework (extension points each language fills)
Highlighting (lexer, annotator, semantic), completion (contributors plus ML-style ranking later), go-to declaration/implementation/usages, Find Usages, structure view, rename/refactorings (with preview and conflict detection), inspections plus quick-fixes (intentions), formatter (a Wadler-style document model, similar to IntelliJ's `FormattingModel`), code style settings, live templates/postfix, parameter info, quick doc, call/type hierarchy, breadcrumbs, line markers.
- **Two backends implement this framework:**
  1. **LSP adapter** (`lsp-types`, `async-lsp`/custom client) covers most languages at "VS Code quality".
  2. **Native** backend for the flagship language: in-process, salsa-backed, PSI-level access, so JetBrains-grade refactorings are possible.

### 2.7 UI toolkit (the biggest "pure Rust" risk)
IntelliJ relies on Swing plus a huge custom component set (`platform/platform-api/ui`, the Kotlin UI DSL, and the new Jewel/Compose UI). Rust has nothing at that level of maturity. Options:
- **GPUI (Zed)**: fastest and proven for an editor, but API churn, Zed-centric, and weak docs. Mac/Linux are good and Windows is newer.
- **Floem (Lapce) / Xilem+Masonry+Vello / Iced / Slint / egui.** egui is immediate-mode, which suits tools but is weak for IDE-scale text and accessibility.
- **Recommendation:** build an own retained-mode toolkit (`oxide-ui`) on the renderer stack below, borrowing GPUI's design rather than depending on GPUI itself. Budget heavily for widgets JetBrains takes for granted:
  - trees with speed search
  - virtualized tables
  - tabs with drag/split
  - tool-window docking
  - popups/balloons/notifications
  - Search Everywhere
  - diff/merge viewers
  - settings forms
  - a layout DSL
  - theming: TOML themes with OxIDE's own keys, switched live (ADR 0017; an IntelliJ `.theme.json` importer could convert into them)
  - HiDPI and IME
  - **accessibility via AccessKit**
- Native menus and file dialogs: `muda`, `rfd`.
- **Renderer decision: Vello vs Skia vs GPUI-style.** An IDE draws mostly rectangles, rounded rectangles, shadows, glyphs and icons. It needs very little general vector graphics.
  - **Skia (`skia-safe`)** is the most proven option, with the best text antialiasing. It breaks the pure-Rust rule, though: a large C++ dependency, heavy builds and big binaries.
  - **Vello** (0.8, March 2026) is promising but pre-1.0. It needs GPU compute shaders, has fixed-size GPU memory buffers, and has no LCD subpixel text or hinting. It has no shipping IDE-scale users yet.
  - **Recommendation:** write a GPUI/Alacritty-style instanced quad and glyph-atlas renderer on `wgpu`. Use `swash` or `skrifa` to rasterize glyphs, `resvg`/`tiny-skia` to rasterize icons into an atlas, and `vello_cpu` or `vello` only for occasional complex vector content.
  - Keep the renderer behind a trait. Add `skia-safe` to the Phase 0 bake-off as a fallback.
- **Final graphics stack:**

  | Layer | Choice |
  |---|---|
  | Windowing and input | `winit` |
  | GPU | `wgpu` (Metal, Vulkan and DX12 behind one API) |
  | Renderer | Own `oxide-render` crate: instanced quads (rounded corners, borders and shadows computed in shaders), glyph atlas, icon atlas. Modeled on GPUI's renderer (Apache 2.0). |
  | Text | `parley` (layout, bidi, shaping via `harfrust`), `swash`/`skrifa` (glyph rasterization and hinting). Own LCD subpixel path. |
  | Icons | `resvg` + `tiny-skia`, rasterized once into the atlas |
  | Complex vectors (rare) | `vello` or `vello_cpu` |
  | Accessibility | `AccessKit` |
- **Animation and frame scheduling are a UI-layer concern, not a renderer one.** Skia doesn't animate either; frameworks above it do. Build these into `oxide-ui`:
  - **Vsync and display-link pacing:** `CADisplayLink` for 120 Hz ProMotion on macOS, DXGI on Windows, Wayland frame callbacks on Linux.
  - **Redraw on demand:** request frames only while something is animating, so the IDE idles at 0% CPU.
  - **Animation system:** timelines, easing curves and springs; transitions can be interrupted and re-targeted mid-flight; honor the OS "reduce motion" setting.
  - **Compositing:** render a layer to a texture once, then animate its transform and opacity cheaply. Redraw only the regions that changed.
  - **Lottie** (only if needed): `velato`.
  - **Phase 0 test:** run a tool-window slide during 120 Hz scrolling over a 100k-line file, with zero dropped frames as the target.

### 2.8 Workbench / IDE shell
Main frame, tool windows (Project, Structure, Problems, Run, Debug, Terminal, VCS, Services), editor tabs and splits, status bar and widgets, **Action system** (`AnAction`, action groups, keymaps including the JB default/macOS keymaps, Find Action), Search Everywhere, Recent Files/Locations, navigation history, notifications, background-task progress UI, Settings dialog with searchable configurables, Welcome screen, project open/close/trust.

### 2.9 Execution & debugging
- Run configurations (types, templates, before-launch tasks), process handling, console with hyperlink filters, test runner UI (tree plus history; the SM test-runner protocol is a good model).
- Debugger framework like XDebugger (`platform/xdebugger-*`): breakpoints of every kind, frames, variables, watches, evaluate expression, inline values. Implemented over **DAP**, plus native backends (lldb/gdb via DAP, codelldb, and probe-rs for embedded Rust).
- Terminal: `alacritty_terminal` (or `wezterm-term`) plus `portable-pty`.

### 2.10 VCS
- Git via **gitoxide (`gix`)**, with `git` CLI fallback for gaps (rebase/merge edge cases). IntelliJ: `platform/vcs-*`, `plugins/git4idea`.
- Changes view and changelists, shelve, commit UI, log graph, blame/annotate gutter, **3-way merge tool**, diff viewer (side-by-side plus unified, word-level; `imara-diff`/`similar`), local history (a JetBrains signature feature that is cheap to replicate).

### 2.11 Build-tool / ecosystem integration
- Each ecosystem needs importers that populate the project model: Cargo (`cargo metadata`), and then Gradle/Maven/npm/etc. if you go beyond Rust.
- Gradle and Maven import is a deep pit. JetBrains runs Gradle's Tooling API on the JVM, so a "pure Rust" IDE would have to spawn a JVM helper for Java projects anyway.

### 2.12 Plugin system
- IntelliJ: in-process JVM plugins with full API access. That is not reproducible in Rust (no stable ABI).
- **Recommendation:** WASM Component Model plugins (`wasmtime` + WIT interfaces, like Zed's extensions) for third-party extensions. First-party features compile in as crates behind the same extension-point traits. Also: TextMate grammars, JB `.theme.json`, and keymap import. Optionally, a marketplace later.

### 2.13 Cross-cutting
Settings persistence and sync, i18n, crash reporting and telemetry (opt-in), auto-update, packaging/signing/notarization (macOS, Windows MSI, Linux AppImage/Flatpak), performance tracing (`tracing` + Tracy/puffin), a UI test harness, and **a large corpus of real projects for regression testing**.

### 2.14 Explicitly out of scope initially (IDEA CE has these)
Java/Kotlin/Groovy deep support, Android, Swing GUI designer, JVM-specific debugger features (HotSwap), Ant, XML/XPath tooling, Markdown preview (requires HTML rendering, which is hard without a webview), database tools, Spring/etc. (Ultimate). Each one is a multi-year effort.

### 2.15 Reusing IntelliJ CE source
- **License:** CE is Apache 2.0, so porting is legal. Keep the license, NOTICE and modification notices. JetBrains' trademarks are not covered.
- **Port the logic, not the code.** Translating Java/Kotlin to Rust line by line fails, because CE assumes a mutable, garbage-collected PSI tree with parent pointers and deep class hierarchies. It also leans on JVM globals such as `ReadAction`, `ProgressManager` and `JavaPsiFacade`.
- **Port order:**
  1. Build a Rust Java front end: parser, PSI-like facade, resolve, and JLS type inference. Use CE's `java-psi-impl` as the reference.
  2. Port the inspections and intentions in bulk; most are small visitors over that facade. LLM-assisted translation is reasonable for this layer.
- **Test fixtures:** reuse CE's `testData` directories (thousands of before/after cases for inspections, quick-fixes, refactorings, completion and formatting) as golden tests.
- **Rust as flagship:** CE has no Rust support and RustRover is closed. The archived, MIT-licensed `intellij-rust` plugin's inspections, intentions and tests can be ported onto rust-analyzer.
- **Upstream drift:** a port is a permanent fork. Track upstream changes by watching CE's test fixtures and porting the deltas.

---

### 2.16 File-type coverage (hit list, D-396)
IntelliJ ships with a file type for nearly everything in a repository; OxIDE should open the same files properly. Each is a language crate (a grammar and a curated highlight query, icons, comments, a server where one exists) or a file type on an existing language (`LanguageContributions::file_types`: by name, or by `#!` interpreter). Done so far: Rust, Markdown, CSS/SCSS, JSON, TOML, YAML, Swift, XML (and its project formats), JS/TS, Mermaid, CSV/TSV, shell scripts (and their dotfiles), WIT; Zig as a plugin; group 1 (D-397) and group 2 (D-398, D-400: INI and git config, properties and `.env`, EditorConfig, ignore files, `.gitattributes`, Dockerfiles, Makefiles, justfiles, patches); of group 3, HTML, C and C++, Protocol Buffers, GraphQL, SQL and Python (D-401), LESS, Svelte, Vue and Astro (D-402), and the shaders, WGSL, GLSL and Metal (D-405): group 3 is done, and its servers (D-408: fetched with the user's package manager; Vue and Astro on the project's own TypeScript; WGSL and GLSL when installed). In order:

1. **Known languages, by name:** `Cargo.lock` and `rust-toolchain` as TOML; `.babelrc`, `.eslintrc`, `.prettierrc`, `Package.resolved`, `.ipynb` as JSON, `tsconfig*.json` as JSON with comments; `.clang-format`, `.yamllint` as YAML.
2. **Config in every repository:** ignore files (`.gitignore`, `.dockerignore`, `.npmignore`…); `.gitattributes`, `.gitmodules`; INI-style (`.editorconfig`, `.ini`, `.cfg`, `.conf`, `.properties`, `.env*`); `Dockerfile`/`Containerfile`; `Makefile`/`*.mk`; `justfile`; `.patch`/`.diff`.
3. **Languages beside ours:** HTML; C and C++ (`-sys` crates, FFI; clangd); Protocol Buffers; GraphQL; SQL (with the database module and the table view); Python (`.py`, `.pyi`, `requirements.txt`); LESS/Sass, Vue, Svelte, Astro; shaders: WGSL (OxIDE's own, through wgpu), then GLSL and Metal.
4. **Breadth:** Go (done: the language D-410, running and tests D-412, debugging D-416, the modules profile D-418); Java, Kotlin and Gradle scripts, Groovy (Jenkinsfile) (done: the spike D-461, the languages and JDKs D-462, the servers D-463, the Gradle profile and run type D-464, the Maven profile and run type D-465, debugging with IntelliJ's debugger D-466, the Application type D-467; ADR 0019); C# (done: the language D-456, running and tests D-457, debugging D-458, the .NET profile D-459); Ruby; PHP; Perl; Lua, Terraform/HCL and Nix (done, D-424); Bazel/Starlark; reStructuredText; `.http` request files; regex inside strings; PowerShell and batch files (with Windows).
5. **Files that want a viewer, not highlighting:** images (and SVG shown as well as its XML), a hex view for binary files, fonts and archives.

**Waiting on TypeScript 7.1: content mappers** (Chris, 2026-11-27). Vue's and Astro's servers run on Volar, which needs TypeScript's JavaScript library; TypeScript 7 has none, so today they take the project's own TypeScript 6 or earlier, and Vue's is pinned to 2 in its standalone mode (D-408). When TypeScript 7.1 ships with content mappers (TypeScript 7 serving embedded languages, `.vue` and `.astro`, by mapping their content to TypeScript), adopt them: serve those files through the project's TypeScript 7 (`tsc --lsp`, D-371) with the framework's mapper, retire the TypeScript-6-only path and the pin, and log a decision that supersedes D-408's Vue and Astro parts.

**Richer editors for two of them** (each its own milestone, with an ADR when it's designed):
- **Xcode projects (`.xcodeproj`):** besides the project file as text, a settings screen as Xcode's project editor: the project and its targets in a sidebar; for a target its General (deployment targets, identity, frameworks), Signing & Capabilities, Build Settings (searchable, levels resolved: target, project, defaults, `.xcconfig`, as Xcode shows them), Build Phases and Info; the schemes. Read first, from `xcodebuild -showBuildSettings -json` and the project file; editing the project file later, carefully (OxIDE doesn't write `project.pbxproj` today, D-335).
- **Shader previews:** a shader file (WGSL first; GLSL and Metal after) gets a live preview beside it, as Markdown's: a fragment shader drawn on a 2D plane, or on a 3D model (a sphere, a cube, a teapot, one of the project's) with a turntable; uniforms for time, resolution and the mouse, and controls for the shader's own; recompiled after each pause in typing, its errors in the editor. It renders through our own wgpu device into a `Surface` (D-333), so it costs a texture, not a process.

## 3. Proposed workspace layout (Cargo, high level)
```
crates/
  oxide-core        # services, extension points, cancellation, threading
  oxide-vfs         # virtual file system, watching, archives
  oxide-project     # workspace/project model entity store
  oxide-text        # rope, undo, document
  oxide-syntax      # rowan/tree-sitter integration, PSI abstraction
  oxide-index       # file/stub indices, dumb mode
  oxide-lang-api    # language-feature traits (completion, refactor, inspect...)
  oxide-lsp         # LSP client → lang-api adapter
  oxide-dap         # DAP client → debugger framework adapter
  oxide-render      # wgpu quad/glyph-atlas renderer, behind a trait
  oxide-ui          # toolkit / widgets / theming / animation & frame scheduling
  oxide-editor      # editor component
  oxide-workbench   # shell, tool windows, actions, keymaps, settings UI
  oxide-exec        # run configs, processes, console, test runner
  oxide-debugger    # XDebugger-like framework
  oxide-vcs / oxide-git
  oxide-diff        # diff/merge engine + viewers
  oxide-terminal
  oxide-plugins     # wasm host, WIT API
  lang-rust         # flagship native language (ra_ap_* + salsa)
  app               # binary
```

---

## 4. Phased roadmap

**Phase 0: architecture spikes (2–4 months)**
- UI toolkit bake-off: render a 100k-line file, a 50k-node tree, and docked tool windows, then measure frame time, IME and accessibility.
- Threading/snapshot model plus salsa prototype.
- Decision records for the toolkit, the plugin ABI (WASM), and the flagship language.

**Phase 1: editor MVP (6–12 months)**
- VFS, project open, rope editor, tree-sitter highlighting, tabs/splits, project tree, Search Everywhere/Find in Files, JB keymap, themes, LSP client (diagnostics, completion, go-to, rename, format), integrated terminal.
- *Outcome:* usable daily for Rust via rust-analyzer-over-LSP.

**Phase 2: IDE platform (12–24 months)**
- Action system completed, settings UI, run configurations, test runner, DAP debugger UI, Git (status, commit, diff, blame, log, merge), local history, indexing plus dumb mode, inspections/intentions framework, WASM plugin API v1.

**Phase 3: JetBrains-grade intelligence for the flagship language (ongoing)**
- Embed rust-analyzer in-process. Add PSI-level structural refactorings (extract/inline/move/change signature with preview), an inspection suite, Structural Search & Replace, ranked completion, Cargo tool window, and debugger visualizers.
- Gaps relative to RustRover are what you build on top of rust-analyzer.

**Phase 4: breadth**
More native languages, or deeper LSP integrations (TS/Python/Go/Java via jdtls).

**Phase 5: tools beyond the editor** (D-527, Chris, 2026-11-28)
The database tool (connections, a schema browser, queries, results in the table view) and the plugin marketplace (finding, installing and trusting plugins). Each starts with an ADR for Chris's choices.

**Closing the gaps to RustRover** (D-581, Chris, 2026-11-29)
[`GAPS.md`](GAPS.md) lists what RustRover's help describes and OxIDE lacks. Its High and Medium gaps were staged by daily-use value (D-581, D-582), and stages S1 to S26 are done. What's left is in [`ROADMAP.md`](ROADMAP.md) (D-1037): remote development and Dev Containers, settings sync and updates, each waiting on an ADR; small follow-ups; and, for later, AI completion, with the database tools and marketplace as Phase 5.

---

## 5. Key risks
1. **UI toolkit maturity.** Accessibility, IME, Windows support, and the sheer number of JB-style widgets. This is the most likely reason the project stalls.
2. **Scope creep toward "total clone".** Without a flagship language, it becomes "Zed with JB keybindings".
3. **Concurrency model.** Retrofitting cancellation and snapshots later is close to impossible.
4. **LSP ceiling.** LSP cannot express IntelliJ-grade refactorings or inspections, so a native backend is required for differentiation.
5. **Java ecosystem.** Real Java/Kotlin support either requires a JVM helper (Gradle, jdtls), which breaks the "pure Rust" rule, or a decade of work. **Decided (Chris, 2026-11-27, ADR 0019, D-461):** IntelliJ Community's own platform runs headless as Java's language server, an OxIDE plugin behind LSP, out of process; OxIDE itself stays Rust. The spike proved it on plain, Gradle and Maven projects.
6. **Rendering rich content** (Markdown/HTML docs, quick-doc popups) without a webview needs a custom rich-text renderer.

## 6. Prior art to study (rather than reinvent)
- **Zed**: GPUI, SumTree, the extension model, collaborative editing.
- **Lapce**: Floem, a WASI plugin model.
- **Helix**: tree-sitter integration and editor core.
- **rust-analyzer**: salsa, rowan, VFS, and an IDE-features crate that is close to IntelliJ's language-API design.
- **intellij-community**:
  - `platform/core-api`, `platform/editor-ui-api`, `platform/lang-api`, `platform/indexing-api`, `platform/workspace/storage`, `platform/xdebugger-api`, `platform/vcs-api`, `platform/execution`, `platform/diff-api`
  - read these as the "interface spec" for what to cover.
- **OpenIDEA**: what you already know about which features users actually reach for.

## 7. Verification / success criteria for each phase
- Per-phase performance budgets enforced in CI: startup <1 s to a usable editor, keystroke <16 ms, indexing throughput on reference repos (e.g. rust-lang/rust, tokio, a large monorepo).
- Feature-parity checklist derived from the IntelliJ CE action list (`Find Action` dump), tracked as a matrix of covered / LSP-covered / native / missing.
- Dogfooding: OxIDE should be developed in OxIDE from the end of Phase 1.
