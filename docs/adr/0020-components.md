# ADR 0020: Components: official add-ons installed from Settings, to slim the bundle

- **Status:** on hold (maintainer, 2026-11-29, D-567), except tools (§4): Settings ▸ Components installs them from their own projects' latest releases, with no index of OxIDE's (D-570). Proposed with the choices the maintainer made (D-562). Since then: languages own their tooling (ADR 0021); third-party plugins are WASM and OxIDE's own native (D-566); the native interface (C ABI or Rust ABI) is undecided (D-567).
- **Builds on:**
  - ADR 0006, D-070 (languages and profiles);
  - ADR 0018 (the plugin API: WASM grammars);
  - the debugger downloads (offered, checked, kept in OxIDE's folder);
  - D-408 (servers fetched with the user's package manager).
- **Relates to:** the Phase 5 marketplace (third-party plugins), which this is not.

## Context

The maintainer asked for "a components selector section of the settings: like a plugin marketplace but only for official components (like wgsl-analyzer, etc). I'd like to be able to cut down on size of the application bundle."

What the bundle is made of (the release binary, 114 MB of sized symbols, 122 MB stripped; measured from its symbol table, D-562):

| What | Size |
|---|---|
| Tree-sitter grammars (C parse tables of ~45 languages) | 46.7 MB |
| Anonymous data (string tables, queries, icons, fonts) | 15.4 MB |
| Rust's `core` and `alloc` | 12.5 MB |
| The Mermaid renderer (`merman_*`) | ~9.2 MB |
| wasmtime and Cranelift (plugins) | 6.0 MB |
| wgpu and naga | 2.0 MB |
| OxIDE's own crates | ~4 MB |

The largest grammars are SQL's (12.9 MB of static library), C#'s (7.1), Swift's (4.2), Kotlin's and C++'s (3.4 each) and TypeScript's (3.0).

Tools such as wgsl-analyzer, glsl_analyzer, ruby-lsp and the debug adapters aren't in the bundle. OxIDE finds them where they're installed, or offers to download a few (the debuggers).

## The maintainer's choices (D-562)

- **Components are** languages (their grammars), heavy optional features (Mermaid first), and language servers and tools.
- **Downloaded languages are native libraries,** built per platform, not WASM packs.
- **Hosted on OxIDE's own GitHub releases:** an index and the files, each checked against a signature from a key built into the app.
- **A small core stays built in:** Rust, Markdown, JSON, TOML, YAML, the config and ignore files, shell scripts and patches. Everything else is a component, offered when a project needs it.

## Decision

1. **Settings ▸ Components** lists every official component: languages, features, tools.
   - **Each row:** its name, what it adds, its size, and whether it's installed, built in, or available.
   - **Actions:** Install, Remove, and Update when a newer build is published for this OxIDE.
   - **Filters:** by kind, and "Used by this project".
   - **When a project needs one:** opening a file with no installed grammar, or a profile wanting a server, offers its component with a notification ("Install the Kotlin component (3.4 MB)?"), as servers' consent does now.
2. **A language is split at its grammar** (recommended; confirm). The language's Rust crate stays built in: its queries, icons, file types, server specs, run templates, refactorings, profile hooks. These are small, and they're Rust, which has no stable ABI to cross a library boundary with. **Only its grammar** (the generated `parser.c` and scanner, 0.3 to 13 MB each) is built into a native library per platform, exporting tree-sitter's own C entry point (`tree_sitter_<name>()`, a stable C ABI versioned by tree-sitter's `LANGUAGE_VERSION`). OxIDE loads it with `libloading`.
   - **Before its grammar is installed,** a language's files open as plain text with the offer above. Its server, run configurations and the rest still work.
   - This captures nearly all of the 46.7 MB with the smallest possible boundary.
3. **A feature is a native library behind a small C ABI of OxIDE's:** for Mermaid, source and theme in, SVG out. It's absent until installed; diagrams show their source with an offer to install.
4. **A tool is the upstream project's own release** (wgsl-analyzer's binary, ruby-lsp through the user's gems, a debug adapter's archive), downloaded as the debuggers are now. Each component entry pins a version, its URLs per platform and their SHA-256. They're installed under OxIDE's components folder and found there first.
5. **The index** (`components.json`) and the files are attached to each OxIDE release on GitHub.
   - **What it lists:** each component's id, kind, version, the OxIDE versions it fits, and per platform its file, size and SHA-256.
   - **Signing:** the index is signed with an Ed25519 key whose public half is built into the app. A file is used only if its hash matches the signed index.
   - **Matching the app:** native libraries are built by CI with the app, for macOS arm64 and x86_64, Windows x64 and Linux x64, so a library always matches its app. On macOS they're signed and notarised with the app's identity.
6. **Where they live:** the user's OxIDE data folder (`components/<id>/<version>/`), never the app bundle, so updating the app doesn't drop them and removing one is deleting its folder. A component whose files are missing or don't match is treated as not installed.
7. **Offline and enterprise:** Settings can install a component from a file (the same signed file), and a folder of components can be pointed at.

## Options considered

- **WASM grammar packs** (one file for every platform, through the plugin loader that exists): simpler to publish and sandboxed, but slower to parse. The maintainer chose native.
- **Whole language crates as native libraries:** they'd need a stable Rust ABI, or every contribution rewritten behind a C one. The grammar split gets the size without either.
- **Keeping everything built in:** no work, no saving.

## Consequences

- **The bundle loses most of its grammars and the Mermaid renderer:** roughly 40 to 50 MB of the 114, measured again once done.
- **The release pipeline grows:** a native library per grammar and platform, signing and notarising them, the signed index. Until CI builds them, development builds keep every grammar built in, behind a cargo feature (`bundled-grammars`, on by default in dev).
- **Supply chain:** official files only, each pinned by hash in a signed index. Third-party plugins stay the Phase 5 marketplace's, under ADR 0018's WASM sandbox.
- **The core set's grammars and everything that runs without a component** keep today's behaviour.

## Revisit

- If tree-sitter changes its C ABI (a new `LANGUAGE_VERSION`), the grammar libraries are rebuilt with the app, as they already are per release.
- If the release pipeline's per-platform builds prove too costly, reconsider WASM packs for the long tail (they could sit beside native ones in the same index).
