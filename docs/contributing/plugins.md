# Plugins

This guide covers OxIDE's plugin system: plugins as WebAssembly components on wasmtime, plugin languages loaded through the same API as built-in ones, WASM grammars, language servers that plugins name, the inspection and action interface, Settings ▸ Plugins and installing, and where native plugins and downloadable components stand. The code is in `oxide-plugins` (a platform crate), `oxide-syntax`'s WASM grammar loading, the workbench's `extensions.rs` and `plugins_page.rs`, the interface in `wit/`, and the examples in `plugins/`. Writing a plugin is documented in [`../plugins.md`](../plugins.md); the research behind the design (call and grammar measurements, options A to D, the native and WASM trade-offs) is in [`../plugin-research.md`](../plugin-research.md). The decisions are [ADR 0018](../adr/0018-plugin-api.md) (the plugin API, accepted) and [ADR 0020](../adr/0020-components.md) (components, on hold); the language model plugins plug into is [ADR 0006](../adr/0006-languages-and-profiles.md) and [ADR 0021](../adr/0021-languages-own-their-tooling.md).

## The model: one language API, two loaders

- **A plugin's language becomes the same `LanguageContributions` a built-in one makes.** `oxide_plugins::PluginLanguage` implements `Language` (grammar, queries, scopes, folds, symbols, doc comments, comment syntax, file icon), so the workbench never knows where a language came from. This is ADR 0018's option C. A new contribution goes into `LanguageContributions` first, and into the manifest or WIT when a plugin needs it. (D-378, maintainer)
- **v1 is language packs plus inspections and actions.** It was built in four milestones: WASM grammars and language packs; language servers behind a consent prompt; inspections and actions in a component; Settings ▸ Plugins, Install from Disk and the authoring guide. (D-378, D-379, D-380, D-381)
- **The performance case for it:** a plugin language's data and rarely run code cost nothing measurable as a plugin (1.5 µs a call, D-043); only its tree-sitter grammar is hot, and running that as WASM costs a little when opening files and nothing noticeable while typing (D-373, below). (D-378)
- **Plugin UI, when it comes, is a declarative widget tree plus surfaces, rendered natively by the host.** Plugins can't hold kit widgets across the WASM boundary, so they describe views over WIT and the host diffs them into widgets, the declarative layer's model (ADR 0003). (D-061, D-565, maintainer)
- **Not yet in the manifest:** file types, doc pages and live templates (`LanguageContributions::live_templates` is Rust-only for now; templates are already XML, but contexts would need a query or a callback). They go into the manifest when a plugin needs them, by ADR 0018's rule. (D-381, D-396, D-431, D-627)
- The marketplace is later work (ADR 0018's note), now on `ROADMAP.md`. (D-527)
- **What's missing next to IntelliJ's extension points is on `ROADMAP.md` ▸ Plugins, in order.** How capabilities beyond the sandbox are granted, how the WIT grows and plugin prompts before the component API are proposed in [ADR 0025](../adr/0025-plugin-api-growth.md), for the maintainers to decide. Plugin inspections don't yet join D-710's catalogue (no Settings entry, severity or suppression). (D-1797045893)

## Plugins are WASM components

- **Plugins are WebAssembly components described in WIT, run on wasmtime.** Each gets its own `Store`, a WASI context with no filesystem, network, environment or arguments, and an epoch deadline. Guests are ordinary Rust crates using `wit-bindgen`, built for `wasm32-wasip2`, which produces a component directly with no extra tooling. (D-043, D-380)
- **Why not native dynamic libraries for third parties:** Rust has no stable ABI, a plugin crash would crash the IDE, and there'd be no sandbox. WASM's roughly 3× compute cost buys isolation, one `.wasm` for every OS and architecture, and the ability to kill stuck plugins. On macOS there is a second reason: a hardened-runtime app loads only libraries signed by its own team (library validation), so third parties' code has to stay WASM. (D-043, D-566, maintainer)
- **Rules for the host:**
  - plugin calls run on worker threads, never the UI thread;
  - never reuse an instance after it traps: drop it, and the next call makes a fresh one;
  - give each call an epoch budget sized to the operation (sleep granularity matters: 50 ticks of 10 ms fired at about 0.74 s in the spike);
  - don't copy whole files into plugins where a host resource will do: expose WIT `resource`s (document or syntax-tree handles). (D-043)
- **Cache compiled code**, keyed by the component's bytes and the engine's compatibility hash. Phase 0's spike (wasmtime 51, M4 Max): compiling 37 ms, loading precompiled 0.15 ms, instantiating 0.3 ms; a call's overhead 1.5 µs (native 0.26 µs); a 3.2 MB file processed in 11.7 ms against 3.5 ms native, copying included; an infinite loop stopped by epoch interruption (10 ms ticks), with a fresh instance in 0.1 ms; about 60 KB per instance. The spike and its draft interface (`oxide:plugin@0.1.0`, world `inspection`) are in `spikes/plugin-spike/`. (D-043, D-380)

## WASM grammars and language packs

- **Plugin grammars are WASM** (tree-sitter's `wasm` feature, on in `oxide-syntax`), so third parties ship no native code. `load_wasm_language(name, bytes)` loads a grammar on one shared engine. A language loaded once parses on any thread, each parser with its own `WasmStore`. (D-072, D-378)
- **Every parser comes from `oxide_syntax::parser_for`** (public), which gives it a `WasmStore` when its language needs one. `Parser::new()` can't run a WASM grammar (it has no store) and silently finds nothing. (D-378, D-501)
- **What WASM grammars cost** (`spikes/grammar-wasm-spike`, its own workspace; tree-sitter 0.27 with `wasm`, wasmtime 48; tree-sitter-rust 0.24.2 and tree-sitter-typescript 0.23.2, native against WASM; M4 Max):
  - a full parse (opening a file) is 1.7 to 2.4× slower: 2.9 to 5 ms for 1,400 lines of Rust, 28 to 48–51 ms for 12,700, 35 to 78–84 ms for 39,000 lines of TypeScript;
  - a reparse after a one-character edit is 1.0 to 1.4× (worst 1.8× on a type-heavy `.d.ts`, 0.73 to 1.28 ms);
  - highlight queries cost the same (the query engine is native either way);
  - loading a grammar takes 18 to 32 ms (compiling 1.1 to 1.4 MB of WASM); on the Zig grammar (692 KB), 18 ms once per run, then 3.9 ms for a parser with its store, once per open file.

  So the cost is real but small and confined to opening files: files of about 4,000 to 5,000 lines miss the 16 ms first-parse budget (D-209) and color a frame or two later. Memory and on-disk caching of compiled grammars weren't measured. (D-373, D-378)
- **What the `wasm` feature costs the build:** the workspace MSRV went from 1.92 to 1.97 (wasmtime 48; the plugin host uses the same copy, so the app has one wasmtime); the release binary from 51.2 to 62.6 MB; a full build about 1.5 minutes longer. (D-378)
- **Neovim-style queries** (`query_style = "neovim"` in the manifest; `oxide_syntax::neovim`) let plugins reuse nvim-treesitter's queries:
  - `Grammar::with_last_pattern_wins()`, since Neovim lets the last matching pattern win where tree-sitter and OxIDE's built-in queries let the first;
  - `#lua-match?` becomes `#match?` with an equivalent regex (character classes, escapes, lazy `-`); tree-sitter would otherwise ignore the predicate and match everything;
  - non-color captures (`@spell`, `@nospell`, `@conceal`, `@_private`) are skipped for every grammar. (D-378)

### The manifest and discovery

- **`plugin.toml`** is parsed as `Manifest`; unknown keys and misspelled values are errors. `discover` searches the data folder's `plugins/` and `OXIDE_PLUGIN_PATH` (to develop a plugin without installing it). A broken manifest is listed with its error rather than skipped silently. `State` (`plugins.json`) holds the plugins turned off. (D-378, D-501)
- **Plugins load once, at startup, in v1.** The language API's strings are `&'static str`, so a plugin's are leaked for the run (each text once). `GrammarContribution::make` is a shared closure (`GrammarMaker`), so a plugin grammar can close over its folder. (D-378)
- **`[language.hierarchy]`** gives a plugin language hierarchy markers: `query` (a `hierarchy.scm` with the captures `hierarchy_query` documents), optional `up` (`supers`, `declaration`, `implementation`) and `down` (`implementation`, `references`). `PluginLanguage::hierarchy` loads the WASM grammar and query the first time a file of the language is shown (nothing at startup); if they fail, the error prints once and the language has no markers. No WIT change: a hierarchy is data. (D-501)
- **`[language.intentions]`**: `query`; optional `not`, `and`, `or`, `negated`, `flipped`, `true`, `false`; the templates `if_else`, `return`, `assign` and `ternary` (one-character placeholders, filled by `intentions_query::fill`); and `surround` templates. Defaults are C's (`!`, `&&`, `||`, `if (…) {…}`, `return …;`), with no ternary unless given. Loaded on first use; a query mistake prints once. (D-513)
- Both are documented in `docs/plugins.md`. (D-501, D-513)

### The Zig example

- `plugins/lang-zig` is the example language pack: tree-sitter-zig 1.1.2 compiled with `tree-sitter build --wasm`, upstream queries unmodified (MIT, license in `queries/LICENSE`), its own icon, and `zls` as its server. Zig has no interfaces or inheritance, so it declares no hierarchy; its WASM grammar with test queries is how the hierarchy and intention manifest paths are tested. (D-378, D-501, D-513)

## Language servers plugins name: consent first

- **OxIDE asks once per plugin before running a program it names.** `LanguageServer` has `consent: Option<Consent>` (who asks, and the key the answer is kept by); built-in servers give `None`, a plugin's gives "The <name> plugin" and `<id>@<version>`. (D-378, D-379, maintainer)
- A server needing consent with no answer for its command line is held: the document waits, as for any server not started yet. The workbench asks with a modal showing the command line, where the program was found, and that it runs with the user's permissions (Allow is the default, Don't Allow on Escape). A program that isn't installed isn't asked about; it shows "not found". (D-379)
- Answers are kept in the data folder's `consent.json` by key, with the command line; a new version or another command asks again, and denied servers show "not allowed". Answers are cached for the run, so no file is read per frame. `consent::forget` clears a plugin's answers. (D-379)
- A manifest's `[language.server]` (command, arguments, and settings and initialization options as TOML tables) becomes a `LanguageServer` rooted by `repository_root`, with standard semantic tokens. (D-379)

## Components: inspections and actions

- **The interface is `wit/oxide-plugin.wit`, `oxide:plugin@1.0.0`.** World `plugin` imports `host.log` and exports `inspect(inspection, path, text) -> list<problem>` (byte ranges, severity, message) and `run-action(action, context) -> result<action-result, string>` (path, text and selection in; edits and a message out). (D-380)
- **The host is `oxide_plugins::host::Code`:** wasmtime 48 with the component model; WASI p2 with no files, network, environment or arguments; one engine and a 10 ms epoch clock thread; each plugin's `Store` made on its first call, one call at a time; deadlines of 2 s per inspection and 5 s per action; a trapped instance dropped and replaced on the next call; compiled code cached in the data folder's `plugin-cache/`, keyed by the component's bytes and the engine's compatibility hash; edits and problems outside the text refused. Measured on an M4 Max: the first call compiled in 14.5 ms, later calls 3.6 µs; the binary grew from 62.6 to 72.4 MB. (D-380)
- **The workbench names no plugin** (`extensions.rs`): `InspectionContribution` and `ActionContribution` are closures run on worker threads, so built-in code can contribute them too. The app passes `oxide_plugins::extensions(&plugins())` to `Workbench::set_extensions`. (D-380)
  - A `Runner` inspects the active file on open and after a 400 ms typing pause, one run at a time. Results apply only to the text version they were made for, and problems go to `Analysis::set_inspected` (shown with or without a language server's).
  - Actions have titles, keys (never a plain key) and a place in the Edit or Code menu, and are enabled only for files they apply to. Edits apply as one undo step (`apply_edits_keeping_caret`), the message as a notice, and nothing at all if the text changed meanwhile.
  - Weak warnings show as warnings for now, since Information would be invisible. Revisit with a weak style.
- **Tests never use the real data folder's cache:** they compile with `extensions_cached_in(.., None)`. (D-380)
- **The example is `plugins/text-tools`:** Rust with `wit-bindgen` 0.63, built by `build.sh` for `wasm32-wasip2` (80 KB), in its own workspace. It has a `todo` inspection, Sort Lines and Remove Duplicate Lines; the text `__OXIDE_SPIN__` makes `inspect` loop forever, for deadline tests. (D-380)

## Settings ▸ Plugins and installing

- **Settings ▸ Plugins** (`plugins_page.rs`, between Editor and Version Control) lists each plugin with its switch, name, version, Show in Finder, Remove (installed plugins only, after confirming), description, a summary of its contributions, and manifest errors in red; Install from Disk… opens a `.oxideplugin`. After a change it says "Changes apply when OxIDE restarts." and offers Restart OxIDE. The workbench names no plugin system: the app gives it a `PluginManager`, implemented by `oxide_plugins::manage::Manager`. (D-381)
- **A `.oxideplugin` is a zip of a plugin's folder** (`plugin.toml` at the top or in one top folder). It is unpacked into a staging folder beside the installed plugins, its manifest checked, and then it replaces any installed plugin with its id. Entries escaping the folder are refused (`enclosed_name`). The `zip` crate is used without default features (deflate through flate2's pure-Rust backend; no C library). Remove deletes the folder and forgets the plugin's consent answers. (D-381)
- **The authoring guide is `docs/plugins.md`:** the folder, `plugin.toml`, building a grammar, Neovim-style queries, the component interface with a Rust example, what code may do, and what's not in v1. Keep it current with the manifest and WIT. (D-381)

## Native plugins and components (on hold)

- **Who runs what, as decided:** third-party plugins are WASM components (ADR 0018's loader, grown with a declarative widget tree plus surfaces for UI). OxIDE's own components (grammars, languages and their tooling) were meant to become native plugins: libraries loaded in process at full speed, signed and notarized by OxIDE. D-566 proposed a native plugin written in Rust throughout with only its exported boundary C-ABI (`extern "C"`, `#[repr(C)]`): each side frees what it allocated, panics are caught at the boundary, and the host's objects (its widget tree) are reached through a table of host functions, never shared Rust types. That boundary is no longer settled: D-567 reopened the choice between a C ABI and a Rust ABI (below). (D-566, D-567, maintainer)
- **Native core-language plugins are on hold, and ADR 0020 is marked on hold** (except tools, which Settings ▸ Components installs from their own projects' releases). Where to pick up: the open choice is the native interface. (D-567, maintainer)
  - A C ABI: components build and patch independently, but the API is C-shaped.
  - A Rust ABI (the maintainer's lean): language crates become components almost as they are and panics unwind into the IDE; it costs splitting the app into shared libraries, releasing app and components in lockstep with a fingerprint check, and Windows' limit of 65,535 exported symbols per DLL.
  - Proposed before deciding: a spike loading one language crate as a Rust `dylib` on macOS (panic caught, fingerprint checked), and the same build on Windows.
  - Crash recovery, either way: a caught panic offers Disable, Roll back or Report; a hard crash is recognized at the next launch from a marker set around calls into a plugin.
- **The ways of running add-on code** (D-565, maintainer): data; WASM components; native helpers out of process (Swift previews keep a native process with shared surfaces, with WASM orchestrating); and official native libraries (C ABI) where speed needs it. Plugins and components install separately from the IDE. Each way's limits, set out in `plugin-research.md` Part 2: WASM costs 1.5 µs a call (D-043), opens grammars about 2× slower and types at the same speed (D-373), has no OS libraries, one thread, and copies data; native code has no sandbox, needs per-platform builds, and under macOS library validation only OxIDE-signed libraries load; helpers cost a process, and Gatekeeper needs third-party executables notarized. Left open then: native grammars for official languages or WASM for all, whether OxIDE's own languages become plugins, and who may ship native helpers; D-566 settled the first two (OxIDE's own grammars and languages become native plugins), and D-567 left the native interface open. A spike was proposed to close the gaps (UI update cost, data copying, a helper's round trip, a native grammar loaded from disk). (D-565)
- **ADR 0020's proposal, kept for when it resumes** (D-562, maintainer): official add-ons from Settings ▸ Components to slim the bundle, covering languages, heavy features (Mermaid) and servers and tools. The maintainer chose native libraries (not WASM packs) for downloaded languages, hosting on OxIDE's GitHub releases with a signed index, and a small built-in core (Rust, Markdown, JSON, TOML, YAML, config and ignore files, shell, patches). Proposed:
  - split a language at its grammar: the Rust crate stays built in, and only the generated parser goes into a per-platform native library exporting tree-sitter's C entry point, loaded with `libloading` (Rust has no stable ABI, and parsers are where the size is);
  - Mermaid behind a small C ABI; tools as pinned upstream releases (version, SHA-256);
  - the index signed with an Ed25519 key built into the app; components in the user's data folder, offered when a project needs one;
  - development builds keep every grammar behind a `bundled-grammars` feature until CI builds the libraries.

  Where the binary's size is (release, symbols sized by address gaps): 114 MB of sized symbols, 122 MB stripped (153 MB with line tables); tree-sitter grammars 46.7 MB (SQL 12.9, C# 7.1, Swift 4.2, Kotlin and C++ 3.4 each, TypeScript 3.0), anonymous data 15.4, `core` and `alloc` 12.5, Mermaid about 9.2, wasmtime and Cranelift 6.0, wgpu and naga 2.0, OxIDE's own crates about 4; the intellij-lsp jar 114 KB. (D-562)
- **The research record** is `docs/plugin-research.md`: Part 1 (formerly `plugins-and-languages.md`) has D-043's call measurements, D-373's grammar spike, what each language part would cost as a plugin, the harder questions (sandbox and capabilities, native integrations, UI, API surface), options A to D, open questions and how to reproduce; Part 2 (formerly `plugin-architecture-options.md`) the ways of running code above. Background for ADR 0018. (D-374, maintainer; merged by D-1100)

## Superseded and historical decisions

All of this area's decisions are cited above. Two were overtaken in part: D-043's draft interface (`oxide:plugin@0.1.0`, world `inspection`) is replaced by D-380's `oxide:plugin@1.0.0`; D-562's components proposal is on hold under D-567, apart from tools.
