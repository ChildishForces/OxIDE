# Language support as plugins: findings

**Status:** findings for a decision still to make (an ADR, Chris's call). Written
2026-11-26 from D-043 (the plugin ABI) and D-373 (the grammar spike). Revisit
when the plugin API v1 or the next language is planned.

## The question

> "I am wondering, in fact, if language support should also be through plugins
> too. Would that have a significant drop in performance?" (Chris)

Today every language (`oxide-lang-*`) and profile (`oxide-profile-*`) is a Rust
crate linked into the `oxide` binary. Plugins exist only as a Phase 0 spike: WASM
components described in WIT, run on wasmtime, each sandboxed, with no files,
network or processes (D-043, `wit/oxide-plugin.wit`, `spikes/plugin-spike`). No
product crate loads plugins yet.

**Short answer:** the performance cost is real but small, and it's confined to
opening files. It isn't a reason against plugins. The hard parts are the sandbox,
the UI, and the API surface.

## What a language contributes, and what it would cost as a plugin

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

## Measurements

### Plugin calls (D-043, `spikes/plugin-spike`, M4 Max)

| Measure | Result |
|---|---|
| Call overhead | 1.5 µs a small call (native 0.26 µs) |
| Compute on a 3.2 MB file | 11.7 ms against 3.5 ms native (3.3×), including copying the text in |
| Loading | compile 37 ms; precompiled 0.15 ms; instantiate 0.3 ms |
| Memory | about 60 KB a live instance |
| Isolation | an endless loop is stopped by epoch interruption; a new instance takes 0.1 ms |

### Grammars (D-373, `spikes/grammar-wasm-spike`, M4 Max, two runs)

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

### What the numbers mean in the editor

- **Typing: unaffected.** Reparses run on the syntax thread and stay well under a frame (worst case 1.3 ms).
- **Opening a file:** D-209 parses files up to 5,000 lines on the UI thread when that fits in 16 ms, so colours show on the first frame.
  - At WASM speed, files of roughly 4,000–5,000 lines would miss that budget and get their colours a frame or two later, from the syntax thread.
  - Larger files already parse there, and would take about twice as long to colour.
- **Each language's first file** pays about 20–30 ms to compile its grammar, once per run. Grammars load lazily already (`Entry::get`).
  - wasmtime can cache compiled modules on disk, but tree-sitter's API doesn't expose it.
  - It would need upstream work or a host-side cache.
- **Highlighting, the editor, rendering, the LSP client:** unchanged; they stay in the host.

## The harder questions

1. **Sandbox and capabilities.** Plugins get no files, network or processes (D-043), but languages need some:
   - reading project files (finding a project's TypeScript, a `Package.swift`, a lockfile);
   - starting programs (run configurations, test runners, project sync).

   This needs host capabilities with permissions: read-only project files, and running a program the plugin declares in its manifest. Zed takes this approach.
2. **Native integrations can't move.** Swift previews drive Apple's private CoreSimulator frameworks through Objective-C, with long-lived host processes; Xcode project handling is similar. Those stay native, first-party code, or need a very large native capability API.
3. **UI.** Profiles contribute tool windows and panels. Plugin UI needs the public component API Chris deferred (D-061): the biggest design job of all.
4. **API surface.** Everything `Language` and `LanguageProfile` do today becomes a WIT interface that must stay stable and versioned.
5. **Development cost.** Every new capability needs a WIT definition, host code and permission handling before a language can use it.

## Options

| | Option | For | Against |
|---|---|---|---|
| A | **All native, as today**; plugins only for small extras (inspections, actions) | Fastest; simplest; deep integrations easy | No third-party languages without a rebuild of OxIDE |
| B | **All languages as WASM plugins**, first-party included | One model; the API is proven by real languages | About 2× slower opening; native integrations (Swift previews) impossible or need huge capabilities; slower to build features |
| C | **One API, two ways of loading it** (recommended). The language/profile API defined once, mirrored in WIT. First-party languages compile natively against it ("built-in plugins", no cost); third parties ship the same thing as WASM. Deep integrations stay native and first-party | No cost for built-ins; a real extension story; the API is exercised by first-party code | Two loading paths to keep in step; the API must cover what built-ins need, or built-ins quietly bypass it |
| D | **Declarative language packs only**: grammar (WASM) plus queries plus a manifest, no plugin code | Small and safe; covers highlighting, structure, comments, a language server | Nothing needing logic (run configurations, test runners, server discovery) |

### Suggested path, if C

1. **v1, declarative packs (option D as the first step):** a third-party grammar in WASM, queries, file types, comments, scopes and symbols, and a language server's command, through a manifest. This needs no code API and covers most languages' basics.
2. **v2, code hooks for rarely run logic:**
   - server discovery and run-command building, with read-only file access and declared programs;
   - test output readers;
   - runnables finders, using host resources (a document handle, not copied text, as D-043 suggests).
3. **v3, UI contributions:** after the component API (D-061).
4. **Throughout:** first-party languages move behind the same API as it grows, compiled natively.

## Open questions

- **Memory** of WASM grammars and stores: not measured yet.
- **Caching compiled grammars:** upstream tree-sitter support, or keep a host-side cache?
- **Permissions:** how they're asked for and shown (per plugin, per project?), and whether first-party built-ins are trusted outright.
- **Packaging:**
  - where plugins come from (a marketplace is Phase 4);
  - signing;
  - updates.
- **Raising the inline-parse budget:** would WASM grammars be worth it (D-209), or is a frame of plain text on 4,000–5,000-line files fine?

## Reproducing

- **Plugin calls:** `spikes/plugin-spike` (see its README; build the plugin first).
- **Grammars:** `spikes/grammar-wasm-spike` (see its README).
  - It's its own Cargo workspace.
  - `tree-sitter build --wasm` (the CLI from npm, `tree-sitter-cli@0.27`) builds the grammars. It downloads a WASI SDK and wasm-opt into `~/.cache/tree-sitter`, about 630 MB.
