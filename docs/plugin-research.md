# Plugins: the research behind the decisions

Two sets of findings, kept for when the plugin decisions are revisited. How to write a plugin is in [`plugins.md`](plugins.md); the decisions are [ADR 0018](adr/0018-plugin-api.md) (the plugin API) and [ADR 0020](adr/0020-components.md) (components, on hold).

- **Part 1** asks whether language support should be plugins too, and what that costs. It has the plugin-call and grammar measurements. The maintainer chose option C (ADR 0018, D-378).
- **Part 2** sets out what each way of running a plugin's code (WASM components, native libraries, native helpers) can and can't do, for D-565 and ADR 0020.

This file merges `plugins-and-languages.md` and `plugin-architecture-options.md` (D-1100).

## Part 1. Language support as plugins (2026-11-26, behind ADR 0018)

**Status:** decided: the maintainer chose option C ([ADR 0018](adr/0018-plugin-api.md), D-378). These
are the findings behind it, written 2026-11-26 from D-043 (the plugin ABI) and
D-373 (the grammar spike).

### The question

> "I am wondering, in fact, if language support should also be through plugins
> too. Would that have a significant drop in performance?" (maintainer)

Today every language (`oxide-lang-*`) and profile (`oxide-profile-*`) is a Rust
crate linked into the `oxide` binary. Plugins exist only as a Phase 0 spike: WASM
components described in WIT, run on wasmtime, each sandboxed, with no files,
network or processes (D-043, `wit/oxide-plugin.wit`, `spikes/plugin-spike`). No
product crate loads plugins yet.

**Short answer:** the performance cost is real but small, and it's confined to
opening files. It isn't a reason against plugins. The hard parts are the sandbox,
the UI, and the API surface.

### What a language contributes, and what it would cost as a plugin

| Contribution | Today | As a plugin | Cost |
|---|---|---|---|
| Highlight, injection and other queries (`.scm`) | Data in the crate | Data in the plugin | None: the query engine stays native in the host |
| Scopes, symbol kinds, folds, comment syntax, file extensions, icons | Data | Data, in a manifest | None: read once at load |
| Language server's command, arguments, settings | Data | Data | None: the server is already its own process |
| **Tree-sitter grammar** (the parser) | Native C, linked | WASM, through tree-sitter's `wasm` feature | **About 2× to open a file, about 1× to type** (below) |
| Finding the server program (e.g. TypeScript 7 vs older, D-371) | Rust, reads files | Plugin code | Negligible (once a project), **but needs read access to project files** |
| Gutter ▶ finders (runnables) | Rust, worker thread | Plugin code, worker thread | Microseconds per call; copying the text is the main cost |
| Run configuration templates: building commands | Rust, `src/run.rs` | Plugin code | Negligible (once a run), **but runs processes** |
| Reading test output | Rust, a line at a time | Plugin code, a line at a time | About 1.5 µs a line |
| Symbol icons, semantic-token mapping | Functions | Plugin code, or better a table | None if a table; per-token calls on the UI thread would be the one trap |
| Profiles' tool windows, panels (Cargo, Xcode navigator, Preview) | Widgets | Plugin UI | Needs a public component API (D-061), the big design job |
| Deep native integrations (Swift previews: CoreSimulator, Objective-C, host processes) | Native | Not possible in WASM | Must stay native |

### Measurements

#### Plugin calls (D-043, `spikes/plugin-spike`, M4 Max)

| Measure | Result |
|---|---|
| Call overhead | 1.5 µs a small call (native 0.26 µs) |
| Compute on a 3.2 MB file | 11.7 ms against 3.5 ms native (3.3×), including copying the text in |
| Loading | compile 37 ms; precompiled 0.15 ms; instantiate 0.3 ms |
| Memory | about 60 KB a live instance |
| Isolation | an endless loop is stopped by epoch interruption; a new instance takes 0.1 ms |

#### Grammars (D-373, `spikes/grammar-wasm-spike`, M4 Max, two runs)

These are the same grammars (tree-sitter-rust 0.24.2, tree-sitter-typescript
0.23.2), native against compiled to WASM with `tree-sitter build --wasm` and
loaded through tree-sitter 0.27's `wasm` feature (wasmtime 48, as Zed does). Both
gave identical trees and captures.

| File | Lines | Open: native | Open: WASM | × | Type: native | Type: WASM | × | Query |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| toggle.rs | 201 | 0.35 ms | 0.63–0.68 ms | 1.8–2.0× | 0.008 ms | 0.010–0.011 ms | 1.3–1.4× | same |
| tabs.rs | 1,388 | 2.9 ms | 5.0–5.2 ms | 1.7–1.8× | 0.03 ms | 0.035 ms | 1.1× | same |
| oxide-workbench lib.rs | 12,728 | 28 ms | 48–51 ms | 1.7–1.8× | 0.16 ms | 0.17 ms | 1.0–1.1× | same |
| typebox guard type.d.ts | 152 | 0.27 ms | 0.56–0.72 ms | 2.1–2.7× | 0.02 ms | 0.022 ms | 1.0–1.1× | same |
| @types/babel__traverse | 1,506 | 3.4 ms | 6.8–7.9 ms | 2.0–2.3× | 0.73 ms | 1.2–1.3 ms | 1.7–1.8× | same |
| TypeScript lib.dom.d.ts | 39,429 | 35 ms | 78–84 ms | 2.2–2.4× | 0.54 ms | 0.55 ms | 1.0× | same |

- "Open" is a full parse; "Type" is a reparse after a one-character edit.
- Loading a grammar takes 18–32 ms each in WASM, to compile 1.1–1.4 MB of WASM. Native grammars are linked in.

#### What the numbers mean in the editor

- **Typing: unaffected.** Reparses run on the syntax thread and stay well under a frame (worst case 1.3 ms).
- **Opening a file:** D-209 parses files up to 5,000 lines on the UI thread when that fits in 16 ms, so colours show on the first frame.
  - At WASM speed, files of roughly 4,000–5,000 lines would miss that budget and get their colours a frame or two later, from the syntax thread.
  - Larger files already parse there, and would take about twice as long to colour.
- **Each language's first file** pays about 20–30 ms to compile its grammar, once per run. Grammars load lazily already (`Entry::get`).
  - wasmtime can cache compiled modules on disk, but tree-sitter's API doesn't expose it.
  - It would need upstream work or a host-side cache.
- **Highlighting, the editor, rendering, the LSP client:** unchanged; they stay in the host.

### The harder questions

1. **Sandbox and capabilities.** Plugins get no files, network or processes (D-043), but languages need some:
   - reading project files (finding a project's TypeScript, a `Package.swift`, a lockfile);
   - starting programs (run configurations, test runners, project sync).

   This needs host capabilities with permissions: read-only project files, and running a program the plugin declares in its manifest. Zed takes this approach.
2. **Native integrations can't move.** Swift previews drive Apple's private CoreSimulator frameworks through Objective-C, with long-lived host processes; Xcode project handling is similar. Those stay native, first-party code, or need a very large native capability API.
3. **UI.** Profiles contribute tool windows and panels. Plugin UI needs the public component API the maintainer deferred (D-061): the biggest design job of all.
4. **API surface.** Everything `Language` and `LanguageProfile` do today becomes a WIT interface that must stay stable and versioned.
5. **Development cost.** Every new capability needs a WIT definition, host code and permission handling before a language can use it.

### Options

| | Option | For | Against |
|---|---|---|---|
| A | **All native, as today**; plugins only for small extras (inspections, actions) | Fastest; simplest; deep integrations easy | No third-party languages without a rebuild of OxIDE |
| B | **All languages as WASM plugins**, first-party included | One model; the API is proven by real languages | About 2× slower opening; native integrations (Swift previews) impossible or need huge capabilities; slower to build features |
| C | **One API, two ways of loading it** (recommended). The language/profile API defined once, mirrored in WIT. First-party languages compile natively against it ("built-in plugins", no cost); third parties ship the same thing as WASM. Deep integrations stay native and first-party | No cost for built-ins; a real extension story; the API is exercised by first-party code | Two loading paths to keep in step; the API must cover what built-ins need, or built-ins quietly bypass it |
| D | **Declarative language packs only**: grammar (WASM) plus queries plus a manifest, no plugin code | Small and safe; covers highlighting, structure, comments, a language server | Nothing needing logic (run configurations, test runners, server discovery) |

#### Suggested path, if C

1. **v1, declarative packs (option D as the first step):** a third-party grammar in WASM, queries, file types, comments, scopes and symbols, and a language server's command, through a manifest. This needs no code API and covers most languages' basics.
2. **v2, code hooks for rarely run logic:**
   - server discovery and run-command building, with read-only file access and declared programs;
   - test output readers;
   - runnables finders, using host resources (a document handle, not copied text, as D-043 suggests).
3. **v3, UI contributions:** after the component API (D-061).
4. **Throughout:** first-party languages move behind the same API as it grows, compiled natively.

### Open questions

- **Memory** of WASM grammars and stores: not measured yet.
- **Caching compiled grammars:** upstream tree-sitter support, or keep a host-side cache?
- **Permissions:** how they're asked for and shown (per plugin, per project?), and whether first-party built-ins are trusted outright.
- **Packaging:**
  - where plugins come from (a marketplace is Phase 4);
  - signing;
  - updates.
- **Raising the inline-parse budget:** would WASM grammars be worth it (D-209), or is a frame of plain text on 4,000–5,000-line files fine?

### Reproducing

- **Plugin calls:** `spikes/plugin-spike`, since removed: check out `b3fcb7ed` and see its README (build the plugin first).
- **Grammars:** `spikes/grammar-wasm-spike` (see its README).
  - It's its own Cargo workspace.
  - `tree-sitter build --wasm` (the CLI from npm, `tree-sitter-cli@0.27`) builds the grammars. It downloads a WASI SDK and wasm-opt into `~/.cache/tree-sitter`, about 630 MB.

## Part 2. Plugins and components: what each way of running code can and can't do (behind ADR 0020)

For D-565. The maintainer's goal: **components installable separately from the IDE**, and **a framework for plugins added later** that can contribute tool windows, UI, languages and more, with **high performance**. The maintainer chose the UI model: **a declarative widget tree plus surfaces**, rendered natively by the host. This page gives the facts behind the other open choices (grammars, whether OxIDE's own languages become plugins, native helpers). Measured numbers are ours; others are marked as general knowledge, or as still to be measured.

### The three ways a plugin's code can run

#### 1. WASM components (wasmtime, in process, sandboxed)

**What it's good at**
- **Portable:** one file runs on every platform and architecture, with no per-platform builds and no code signing per platform.
- **Safe by construction:** a plugin sees only what the host grants (its arguments, or capabilities such as "read this project", "run this program", "use the network"). A bug or a malicious plugin can't touch the user's files or memory beyond that, and a runaway call is stopped by an epoch deadline.
- **Cheap to call:** **1.5 µs a call** (D-043). Compiled by Cranelift to machine code and cached on disk, so a plugin starts in milliseconds after its first run.
- **Many languages:** Rust (best), C and C++, Go (TinyGo); JavaScript and Python through componentizers, but those are large and slow.

**Its limits**
- **Speed:** compute runs at roughly **1.2–2.5× native time** (general knowledge; our grammar measurement below is the hard number). Bounds checks and no direct SIMD beyond WASM's 128-bit set.
- **Grammars, measured (D-373):** opening a file is **1.7–2.4× slower** (2.9 → 5 ms for 1,400 lines of Rust; 28 → 48 ms for 12,700; 35 → 80 ms for 39,000 lines of TypeScript). Typing is **1.0–1.4×** (at most 0.55 ms), and the first file of a language costs about 25 ms to compile the grammar.
- **No operating system:** a plugin can't call Apple's, Microsoft's or Linux's own libraries: no Metal, no CoreFoundation, no Swift compiler, no Xcode, no loading native libraries. Anything like that must be the host's (a capability) or a native helper's (below).
- **One thread per instance:** WASM threads aren't usable in components yet (general knowledge). The host can run several instances, and long work runs on the host's worker threads, but a plugin can't parallelise inside itself.
- **4 GB of memory per instance** (32-bit addresses), plenty for a plugin's logic.
- **Data is copied across the boundary:** strings and lists are copied at memory speed, so a 5 MB file is about 1–2 ms (general knowledge; to measure). Big things (documents, trees) should stay in the host and be read in pieces through handles. A design rule, not a blocker.
- **Debugging** a plugin is harder than debugging native code (logs; wasmtime supports debuggers partially).

#### 2. Native libraries (in process, full speed)

**What it's good at**
- **Full native speed,** no copying, no sandbox overhead.

**Its limits**
- **Only through a C ABI** (or Rust's own ABI with an identical compiler and shared platform libraries; see the earlier note). Fine for narrow things like a grammar (`tree_sitter_<lang>()` is already C), but impractical for a whole language's API surface.
- **No sandbox:** a library can do anything the IDE can (read every file, send anything anywhere), and **a crash or memory bug takes the IDE down.**
- **Per-platform builds:** macOS arm64 and x86_64, Windows x64 and arm64, Linux x64 and arm64, each built, signed and published.
- **macOS's library validation:** a hardened-runtime app (needed for notarisation) can load only libraries signed by **its own team**. Official libraries are fine. **Third-party native libraries would need OxIDE to turn library validation off** (an entitlement), which weakens the whole app's protection. Effectively: **native libraries for official components only.**

#### 3. Native helpers (separate processes)

**What it's good at**
- **Full OS access:** compile and run Swift previews, talk to Xcode, debuggers, profilers, anything.
- **Any language:** Swift, C++, Go, Java…
- **A crash can't take the IDE down;** it's restarted.
- **No ABI problem:** it speaks a protocol over pipes or sockets, as language servers, debug adapters and coding agents already do (LSP, DAP, ACP).
- **Pictures at full speed** through shared surfaces: frames in shared memory, or a native layer on macOS. **This is how Swift previews already work** (D-333, D-347): a separate preview host process builds, runs and renders, and the IDE shows its frames.

**Its limits**
- **Cost per process:** starting one takes about 10–50 ms, and it uses about 5–30 MB of memory (general knowledge; to measure ours).
- **A message round trip** takes tens of microseconds (general knowledge; to measure). Fine for builds, previews and debuggers; too slow for per-keystroke, per-token work, which belongs in WASM or the host.
- **Per-platform builds and signing,** as native libraries.
- **macOS Gatekeeper:** a downloaded executable is quarantined and blocked unless it's signed and notarised. Official helpers are signed and notarised by OxIDE. **A third party's helper would need its developer to sign and notarise it** (an Apple developer account), or OxIDE to clear the quarantine flag after asking the user, a security trade-off.
- **Unsandboxed:** the user has to trust it (OxIDE asks before first running it, as ADR 0018 does for programs).

### How the open choices depend on these

#### Grammars (native for official, or WASM for all?)
- **Official grammars** can be native libraries, because OxIDE signs them, so library validation is fine. They'd be full speed, at the cost of per-platform builds in the release pipeline.
- **Third-party grammars** can only be WASM, given library validation (2× slower to open, same typing).
- **WASM for all** means everyone is equal, with one file per component and no per-platform pipeline for grammars, at 2× open cost.
- **The deciding question:** is a 2× slower file open (milliseconds; a frame or two later colours on 4,000+ line files) acceptable for official languages, to keep components single-file and the pipeline simple?

#### OxIDE's own languages as plugins?
- **What it would need,** beyond today's v1 API (languages as data, inspections, actions): tool windows (the widget tree, chosen), project sync, run configuration types and their runners, debug plans, intentions and refactorings, hierarchy, test-output readers, settings pages, and access to the project's files and to running programs (capabilities).
- **Hot paths** must stay data or host-side, never a WASM call per token or per keystroke. For example, a language's semantic-token mapping becomes a table in its manifest rather than a function. Today several `LanguageContributions` hooks are Rust functions called often; each would be reviewed as data, a WASM call off the UI thread, or host code.
- **Native-only parts** become native helpers: Swift previews and Xcode's build server (already processes), and anything calling Apple's frameworks.
- **Pros:** the API is proven by OxIDE's own use before third parties rely on it; the bundle shrinks to a core; languages update without an app release.
- **Cons:** a large porting effort (eight languages with tooling, 40-odd without), and every feature waits for its API.
- **A middle path:** port one small language end to end first (Lua or TOML), then one with tooling (Go), measuring each, before deciding on the rest.

#### Native helpers: anyone, or official only?
- **Official only:** simple trust. Third-party plugins are WASM and can run only programs the user already has (with consent), such as their own language server.
- **Anyone:** third parties can ship previews and integrations like Swift's. On macOS they need notarisation or a quarantine override, and a native process is always unsandboxed: the user's trust, asked once.

### What we could measure next (a short spike) to close the gaps
1. **Plugin UI cost:** a WASM plugin building and updating a 10,000-row tree tool window through the widget tree. The time per update, against a native tool window.
2. **Data across the boundary:** handing a 5 MB document to a WASM call by copy, against reading it through a host handle in pieces.
3. **A native helper's round trip and start-up,** with a frame through a shared surface (our existing preview path), measured.
4. **A grammar loaded as a native library from disk,** against built in: checking it's the same speed, and timing the load.
