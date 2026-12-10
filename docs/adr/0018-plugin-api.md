# ADR 0018: The plugin API — one language API, loaded natively or as WASM

- **Status:** accepted (maintainer, 2026-11-26). Each choice was the recommended option:
  - option C of [`plugin-research.md`](../plugin-research.md), Part 1;
  - v1 is language packs plus inspections and actions;
  - OxIDE asks once per plugin before running a program it names;
  - plugins live in a folder, managed in Settings ▸ Plugins and installed from disk.

  Logged as D-378.
- **Supersedes:** D-043's Phase 0 draft world (`inspection`, `oxide:plugin@0.1.0`), which becomes `oxide:plugin@1.0.0`.
- **Builds on:**
  - D-043 (WASM components on wasmtime, sandboxed);
  - D-373 (WASM grammars cost about 2× when opening a file, nothing while typing);
  - ADR 0006 (languages and profiles);
  - ADR 0008 (settings).

## Context

Every language in OxIDE is a Rust crate linked into the binary (`oxide-lang-*`, implementing `oxide_workbench::language::Language`). The maintainer asked whether language support should come through plugins too. The findings ([`plugin-research.md`](../plugin-research.md), Part 1) showed:
- the cost is confined to opening files;
- the harder questions are the sandbox, native integrations, UI and the API's surface.

## Decision

1. **One API, two loaders (option C).**
   - The language API is `LanguageContributions`, what `Language::contributions` returns. Built-in languages keep implementing it natively, at no cost.
   - A plugin is turned into the same contributions by the plugin loader (`oxide-plugins`), as a `PluginLanguage: Language`. The workbench can't tell them apart.
   - Native-only integrations (Swift previews, Xcode projects, the Cargo tool window) stay first-party.
   - As the API grows, a contribution is added to `LanguageContributions` first and mirrored in the manifest or WIT when plugins need it.
2. **A plugin is a folder:** `plugins/<id>/` in OxIDE's data folder, holding:
   - `plugin.toml`, the manifest: id, name, version, description, authors;
   - its languages;
   - its inspections and actions;
   - an optional `plugin.wasm` component for code.
3. **v1 contributions:**
   - **Language packs (data):**
     - file extensions and names;
     - a tree-sitter grammar compiled to WASM (`tree-sitter build --wasm`), loaded through tree-sitter's `wasm` feature;
     - highlight and injection queries;
     - folds, scopes and symbol kinds;
     - comment syntax and an SVG file icon;
     - a language server: command, arguments and initialization settings.
   - **Inspections (code):** `inspect(inspection, path, text) -> list<problem>`, run on a worker thread after edits. Their problems show in the editor and the Problems view, as a language server's do.
   - **Actions (code):** declared in the manifest with an id, title, optional keys and a menu (Code or Edit). `run-action(id, context) -> action-result` gets the file's path, text and selection, and returns edits and a message. The host applies the edits as one undo step.
4. **WIT `oxide:plugin@1.0.0`:** one world, `plugin`. It imports `host.log`, and exports `inspect` and `run-action`; a plugin without one of them returns nothing.
5. **Sandbox (D-043, unchanged):**
   - **What a component gets:** no files, network or environment. Text comes in as arguments.
   - **How it runs:** each plugin has its own `Store` on its own worker thread.
   - **Runaway code:** an epoch deadline per call stops it, and an instance that traps is replaced.
   - **Compiled code:** cached on disk, keyed by the component's hash and wasmtime's version.
6. **Trust: ask once per plugin.**
   - Running a program a manifest names (a language server) is the one capability v1 grants beyond the sandbox.
   - The first time, a dialog names the plugin and the exact command line. The answer, Allow or Don't Allow, is remembered with the plugin's version and the command, and asked again if either changes.
   - Built-in languages are trusted outright.
7. **Managing plugins:**
   - Settings ▸ Plugins lists the installed plugins (name, version, what each contributes, any load error), turns each on or off, and removes them.
   - Install from Disk… takes a `.oxideplugin` file (a zip of the folder).
   - Changes apply on restart in v1; the page says so.
   - A marketplace stays Phase 4. (Moved to Phase 5, D-527.)
8. **One wasmtime.** The plugin host uses the wasmtime that tree-sitter's `wasm` feature brings (48), with the component model turned on, not a second copy. The workspace's MSRV rises from 1.92 to 1.97 (wasmtime's).

## Consequences

- Third parties can add a language (highlighting, structure, comments, a language server) with no code, and inspections and actions with a little Rust (or any language that targets WASM components).
- Plugin languages open files about 2× slower than built-in ones (D-373). Their first file costs about 20–30 ms to compile the grammar, cached afterwards. Typing is unaffected.
- Every parser that may meet a plugin grammar carries a tree-sitter `WasmStore`; `oxide-syntax` keeps one per parsing thread.
- The binary grows by wasmtime's size (measured in D-378).
- The manifest and WIT are a public contract from v1: changes after that are additive, or a new major version alongside the old.
- **Not in v1** (later versions, in this order):
  - code hooks with read-only project files and declared programs: server discovery, run configurations, test output readers;
  - UI contributions, after the component API (D-061);
  - live install and removal without a restart.
